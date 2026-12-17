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
/// 使用 Windows Shell（<c>IShellItemImageFactory</c>）生成缩略图，从而复用系统的解码器与
/// 缩略图缓存。COM 调用必须在 STA 线程上执行，因此由一个专用的 STA 单元后台线程处理所有请求。
/// </summary>
internal sealed class ShellThumbnailGenerator : IThumbnailGenerator
{
    private const int ThumbnailSize = 480;
    private const int JpegQuality = 85;

    private const int SiiGbfBiggersizeOk = 0x00000001;
    private const int SiiGbfThumbnailOnly = 0x00000008;

    private const int CoInitApartmentThreaded = 0x2;

    /// <summary>处理 Shell 请求的 STA 线程数量；缩略图生成串行执行，只需一个工作线程。</summary>
    private const int WorkerCount = 1;

    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(30);
    private static readonly Guid ShellItemImageFactoryIid = new("bcc18b79-ba16-442f-80c4-8a59c30c463b");

    private readonly BlockingCollection<ShellRequest> _requests = new();

    /// <summary>启动处理 Shell 请求的 STA 工作线程。</summary>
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
            // 调用方已放弃；工作线程发现取消后就会跳过写文件。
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
            // Windows 上 COM 总是可用的；工作线程就在没有单元的情况下继续运行。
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
                // 无需释放任何内容。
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
            // 优先使用已缓存的缩略图：仅缩略图标志绝不会返回图标。
            source = GetThumbnail(request.Request.SourcePath, SiiGbfBiggersizeOk | SiiGbfThumbnailOnly);

            if (source is null)
            {
                // 没有缓存：让 Shell 用已安装的处理程序提取缩略图。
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
    /// 向 Shell 请求某个文件的缩略图，并以位图源的形式返回。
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
    /// 当未使用仅缩略图标志提取出的位图看起来是该文件类型的图标时返回 true：Shell 会把该图标
    /// 居中绘制在正方形画布上，而真正的缩略图会保留媒体的宽高比。因此正方形图片交给兜底生成器
    /// 处理，由它生成正确的缩略图。
    /// </summary>
    private static bool IsIcon(BitmapSource source) =>
        source.PixelWidth == source.PixelHeight;

    /// <summary>
    /// 缩小 Shell 返回的、尺寸超过缩略图框的缩略图；较小的缩略图保持原样，
    /// 缩略图永远不会被放大。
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
