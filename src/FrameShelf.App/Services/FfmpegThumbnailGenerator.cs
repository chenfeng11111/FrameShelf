using System.Diagnostics;
using System.Globalization;
using System.IO;

namespace FrameShelf.App.Services;

/// <summary>
/// 用 ffmpeg 提取视频的一帧。该帧会在不改动宽高比的前提下缩放到 480 像素的框内，
/// 并且永远不会被放大。
/// </summary>
internal sealed class FfmpegThumbnailGenerator : IThumbnailGenerator
{
    private const string DefaultExecutable = "ffmpeg";

    private const string ScaleFilter =
        "scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease";

    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(30);

    /// <inheritdoc />
    public async Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(request);

        var executable = ResolveExecutable(request.FfmpegPath);

        if (executable is null)
        {
            return false;
        }

        // 第一次尝试会跳到文件内部的某个位置；较短的片段在该位置可能没有帧。
        if (await RunAsync(executable, request, seekSeconds: 1, cancellationToken).ConfigureAwait(false))
        {
            return true;
        }

        return await RunAsync(executable, request, seekSeconds: 0, cancellationToken).ConfigureAwait(false);
    }

    private static string? ResolveExecutable(string? configuredPath)
    {
        if (!string.IsNullOrWhiteSpace(configuredPath))
        {
            return configuredPath.Trim();
        }

        return DefaultExecutable;
    }

    private static async Task<bool> RunAsync(
        string executable,
        ThumbnailRequest request,
        int seekSeconds,
        CancellationToken cancellationToken)
    {
        var startInfo = new ProcessStartInfo(executable)
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            WindowStyle = ProcessWindowStyle.Hidden,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };

        startInfo.ArgumentList.Add("-hide_banner");
        startInfo.ArgumentList.Add("-loglevel");
        startInfo.ArgumentList.Add("error");
        startInfo.ArgumentList.Add("-y");
        startInfo.ArgumentList.Add("-ss");
        startInfo.ArgumentList.Add(seekSeconds.ToString(CultureInfo.InvariantCulture));
        startInfo.ArgumentList.Add("-i");
        startInfo.ArgumentList.Add(request.SourcePath);
        startInfo.ArgumentList.Add("-frames:v");
        startInfo.ArgumentList.Add("1");
        startInfo.ArgumentList.Add("-vf");
        startInfo.ArgumentList.Add(ScaleFilter);

        // 缓存写入的是 ".tmp" 文件，因此无法根据扩展名推断出封装器。
        startInfo.ArgumentList.Add("-f");
        startInfo.ArgumentList.Add("image2");
        startInfo.ArgumentList.Add("-update");
        startInfo.ArgumentList.Add("1");
        startInfo.ArgumentList.Add(request.DestinationPath);

        using var process = new Process { StartInfo = startInfo };

        try
        {
            if (!process.Start())
            {
                return false;
            }
        }
        catch (Exception exception) when (
            exception is System.ComponentModel.Win32Exception
            or InvalidOperationException
            or FileNotFoundException
            or PlatformNotSupportedException)
        {
            // ffmpeg 未安装或无法启动。
            return false;
        }

        var standardOutput = process.StandardOutput.ReadToEndAsync();
        var standardError = process.StandardError.ReadToEndAsync();

        using var timeout = new CancellationTokenSource(Timeout);
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, timeout.Token);

        try
        {
            await process.WaitForExitAsync(linked.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            Kill(process);

            cancellationToken.ThrowIfCancellationRequested();
            return false;
        }
        finally
        {
            await DrainAsync(standardOutput).ConfigureAwait(false);
            await DrainAsync(standardError).ConfigureAwait(false);
        }

        return process.ExitCode == 0 && HasContent(request.DestinationPath);
    }

    private static bool HasContent(string path)
    {
        try
        {
            return File.Exists(path) && new FileInfo(path).Length > 0;
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    private static void Kill(Process process)
    {
        try
        {
            if (!process.HasExited)
            {
                process.Kill(entireProcessTree: true);
            }
        }
        catch (Exception exception) when (
            exception is InvalidOperationException
            or NotSupportedException
            or System.ComponentModel.Win32Exception)
        {
            // 进程已经结束。
        }
    }

    private static async Task DrainAsync(Task<string> reader)
    {
        try
        {
            await reader.ConfigureAwait(false);
        }
        catch (Exception exception) when (exception is IOException or ObjectDisposedException)
        {
            // ffmpeg 停止过程中管道被关闭。
        }
    }
}
