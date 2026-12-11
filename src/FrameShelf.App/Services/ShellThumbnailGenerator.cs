using System.Collections.Concurrent;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace FrameShelf.App.Services;

/// <summary>
/// Produces thumbnails with the Windows Shell (<c>IShellItemImageFactory</c>), which reuses the
/// decoders and the thumbnail cache of the system. The COM call has to run on an STA thread,
/// therefore a dedicated background thread with an STA apartment serves all requests.
/// </summary>
internal sealed class ShellThumbnailGenerator : IThumbnailGenerator
{
    private const int ThumbnailSize = 480;
    private const int JpegQuality = 85;

    private const int SiiGbfBiggersizeOk = 0x00000001;
    private const int SiiGbfThumbnailOnly = 0x00000008;

    private const int CoInitApartmentThreaded = 0x2;

    /// <summary>Number of STA threads that serve the Shell requests in parallel.</summary>
    private const int WorkerCount = 4;

    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(30);
    private static readonly Guid ShellItemImageFactoryIid = new("bcc18b79-ba16-442f-80c4-8a59c30c463b");

    private readonly BlockingCollection<ShellRequest> _requests = new();

    /// <summary>Starts the STA worker threads that serve the Shell requests.</summary>
    public ShellThumbnailGenerator()
    {
        for (var index = 0; index < WorkerCount; index++)
        {
            var worker = new Thread(ProcessRequests)
            {
                IsBackground = true,
                Name = "FrameShelf.ShellThumbnails." + (index + 1).ToString(CultureInfo.InvariantCulture)
            };

            worker.SetApartmentState(ApartmentState.STA);
            worker.Start();
        }
    }

    /// <inheritdoc />
    public async Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(request);

        using var timeout = new CancellationTokenSource(Timeout);
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, timeout.Token);

        var completion = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var shellRequest = new ShellRequest(request, linked.Token, completion);

        if (!_requests.TryAdd(shellRequest))
        {
            return false;
        }

        try
        {
            return await completion.Task.WaitAsync(linked.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            // The caller gave up; the worker skips writing the file when it notices the cancellation.
            completion.TrySetResult(false);

            cancellationToken.ThrowIfCancellationRequested();
            return false;
        }
    }

    private void ProcessRequests()
    {
        try
        {
            CoInitializeEx(IntPtr.Zero, CoInitApartmentThreaded);
        }
        catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException)
        {
            // COM is always available on Windows; the worker keeps running without an apartment.
        }

        try
        {
            foreach (var request in _requests.GetConsumingEnumerable())
            {
                var success = false;

                try
                {
                    success = WriteThumbnail(request);
                }
                catch (Exception)
                {
                    success = false;
                }

                request.Completion.TrySetResult(success);
            }
        }
        finally
        {
            try
            {
                CoUninitialize();
            }
            catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException)
            {
                // Nothing to release.
            }
        }
    }

    private static bool WriteThumbnail(ShellRequest request)
    {
        if (request.CancellationToken.IsCancellationRequested)
        {
            return false;
        }

        BitmapSource? source;

        try
        {
            // A cached thumbnail is preferred: the thumbnail-only flag never answers with an icon.
            source = GetThumbnail(request.Request.SourcePath, SiiGbfBiggersizeOk | SiiGbfThumbnailOnly);

            if (source is null)
            {
                // Nothing cached: let the Shell extract a thumbnail with the installed handlers.
                var generated = GetThumbnail(request.Request.SourcePath, SiiGbfBiggersizeOk);

                if (generated is null || IsIcon(generated))
                {
                    return false;
                }

                source = generated;
            }
        }
        catch (Exception)
        {
            return false;
        }

        if (request.CancellationToken.IsCancellationRequested)
        {
            return false;
        }

        try
        {
            var encoder = new JpegBitmapEncoder { QualityLevel = JpegQuality };

            using (var stream = new FileStream(
                request.Request.DestinationPath,
                FileMode.Create,
                FileAccess.Write,
                FileShare.None))
            {
                encoder.Frames.Add(BitmapFrame.Create(LimitSize(source)));
                encoder.Save(stream);
            }

            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }

    /// <summary>
    /// Asks the Shell for the thumbnail of a file and returns it as a bitmap source.
    /// </summary>
    private static BitmapSource? GetThumbnail(string sourcePath, int flags)
    {
        var bitmap = IntPtr.Zero;

        try
        {
            var iid = ShellItemImageFactoryIid;

            SHCreateItemFromParsingName(sourcePath, IntPtr.Zero, ref iid, out var factory);

            if (factory is not IShellItemImageFactory imageFactory)
            {
                return null;
            }

            imageFactory.GetImage(
                new Size { cx = ThumbnailSize, cy = ThumbnailSize },
                flags,
                out bitmap);

            if (bitmap == IntPtr.Zero)
            {
                return null;
            }

            var source = Imaging.CreateBitmapSourceFromHBitmap(
                bitmap,
                IntPtr.Zero,
                Int32Rect.Empty,
                BitmapSizeOptions.FromEmptyOptions());

            source.Freeze();

            if (source.PixelWidth <= 0 || source.PixelHeight <= 0)
            {
                return null;
            }

            return source;
        }
        catch (Exception)
        {
            return null;
        }
        finally
        {
            if (bitmap != IntPtr.Zero)
            {
                DeleteObject(bitmap);
            }
        }
    }

    /// <summary>
    /// Returns true when a bitmap extracted without the thumbnail-only flag looks like the icon of
    /// the file type: the Shell draws that icon centered on a square canvas, while a real thumbnail
    /// keeps the aspect ratio of the media. A square picture is therefore left to the fallback
    /// generator, which produces a correct thumbnail.
    /// </summary>
    private static bool IsIcon(BitmapSource source) =>
        source.PixelWidth == source.PixelHeight;

    /// <summary>
    /// Shrinks a thumbnail that the Shell returned larger than the thumbnail box; smaller ones
    /// are kept as they are, a thumbnail is never enlarged.
    /// </summary>
    private static BitmapSource LimitSize(BitmapSource source)
    {
        if (source.PixelWidth <= ThumbnailSize && source.PixelHeight <= ThumbnailSize)
        {
            return source;
        }

        var scale = Math.Min(
            (double)ThumbnailSize / source.PixelWidth,
            (double)ThumbnailSize / source.PixelHeight);

        var scaled = new TransformedBitmap(source, new ScaleTransform(scale, scale));
        scaled.Freeze();

        return scaled;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    private static extern void SHCreateItemFromParsingName(
        [MarshalAs(UnmanagedType.LPWStr)] string path,
        IntPtr bindContext,
        ref Guid interfaceId,
        [MarshalAs(UnmanagedType.Interface)] out object item);

    [DllImport("gdi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DeleteObject(IntPtr handle);

    [DllImport("ole32.dll")]
    private static extern int CoInitializeEx(IntPtr reserved, int coInit);

    [DllImport("ole32.dll")]
    private static extern void CoUninitialize();

    [StructLayout(LayoutKind.Sequential)]
    private struct Size
    {
        public int cx;
        public int cy;
    }

    [ComImport]
    [Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItemImageFactory
    {
        void GetImage(Size size, int flags, out IntPtr bitmap);
    }

    private sealed class ShellRequest
    {
        public ShellRequest(
            ThumbnailRequest request,
            CancellationToken cancellationToken,
            TaskCompletionSource<bool> completion)
        {
            Request = request;
            CancellationToken = cancellationToken;
            Completion = completion;
        }

        public ThumbnailRequest Request { get; }

        public CancellationToken CancellationToken { get; }

        public TaskCompletionSource<bool> Completion { get; }
    }
}
