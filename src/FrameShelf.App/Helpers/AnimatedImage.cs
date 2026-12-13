using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 解码为完整帧的动图。预览面板按计时器播放这些帧；本类型持有位图并回答某个时间点对应哪一帧，
/// 因此无需解码器即可测试计时逻辑。
/// </summary>
internal sealed class AnimatedImage : IDisposable
{
    /// <summary>永久重复播放的动画的播放次数。</summary>
    public const int InfinitePlayCount = int.MaxValue;

    /// <summary>低于该值的帧延迟会被替换为 <see cref="ShortFrameMilliseconds"/>。</summary>
    public const int MinimumFrameMilliseconds = 20;

    /// <summary>用于延迟缺失或过短的帧的时长；浏览器也是这么处理的。</summary>
    public const int ShortFrameMilliseconds = 100;

    /// <summary>可接受的最长帧延迟；损坏的文件可能声称长达数小时。</summary>
    public const int MaximumFrameMilliseconds = 60_000;

    private bool _disposed;

    /// <summary>用数量相等的帧与时长创建动画。</summary>
    public AnimatedImage(
        IReadOnlyList<SKBitmap> frames,
        IReadOnlyList<TimeSpan> durations,
        int playCount,
        SKEncodedOrigin origin = SKEncodedOrigin.TopLeft)
    {
        ArgumentNullException.ThrowIfNull(frames);
        ArgumentNullException.ThrowIfNull(durations);

        if (frames.Count == 0)
        {
            throw new ArgumentException("An animation needs at least one frame.", nameof(frames));
        }

        if (frames.Count != durations.Count)
        {
            throw new ArgumentException("Every frame needs a duration.", nameof(durations));
        }

        Frames = frames;
        Durations = durations;
        PlayCount = Math.Max(1, playCount);
        Origin = origin;

        var ticks = 0L;

        foreach (var duration in durations)
        {
            ticks += Math.Max(0, duration.Ticks);
        }

        CycleDuration = TimeSpan.FromTicks(ticks);
    }

    /// <summary>完整的帧；每一帧都已包含其前面各帧的合成结果。</summary>
    public IReadOnlyList<SKBitmap> Frames { get; }

    /// <summary>每一帧保持可见的时长。</summary>
    public IReadOnlyList<TimeSpan> Durations { get; }

    /// <summary>帧的播放次数；<see cref="InfinitePlayCount"/> 表示永久播放。</summary>
    public int PlayCount { get; }

    /// <summary>图片中编码的方向；预览在绘制帧时会应用该方向。</summary>
    public SKEncodedOrigin Origin { get; }

    /// <summary>完整播放一遍所有帧的时长。</summary>
    public TimeSpan CycleDuration { get; }

    /// <summary>把以毫秒表示的 GIF 帧延迟转换为可播放的时长。</summary>
    public static TimeSpan NormalizeDuration(int milliseconds)
    {
        if (milliseconds < MinimumFrameMilliseconds)
        {
            return TimeSpan.FromMilliseconds(ShortFrameMilliseconds);
        }

        return TimeSpan.FromMilliseconds(Math.Min(milliseconds, MaximumFrameMilliseconds));
    }

    /// <summary>
    /// 返回给定播放时间后可见的帧；有限次动画已播完全部遍数时返回 -1。
    /// </summary>
    public int GetFrameIndex(TimeSpan elapsed) => GetFrameIndex(Durations, PlayCount, elapsed);

    /// <summary>给定帧在一遍播放内的起始时刻；传入帧数量本身则得到一轮的时长。</summary>
    public TimeSpan GetFrameStart(int index)
    {
        if (index <= 0)
        {
            return TimeSpan.Zero;
        }

        if (index >= Durations.Count)
        {
            return CycleDuration;
        }

        var ticks = 0L;

        for (var frame = 0; frame < index; frame++)
        {
            ticks += Math.Max(0, Durations[frame].Ticks);
        }

        return TimeSpan.FromTicks(ticks);
    }

    /// <summary>
    /// 根据时长列表和播放次数，返回给定播放时间后可见的帧；-1 表示有限次动画已结束。
    /// </summary>
    public static int GetFrameIndex(IReadOnlyList<TimeSpan> durations, int playCount, TimeSpan elapsed)
    {
        ArgumentNullException.ThrowIfNull(durations);

        if (durations.Count == 0)
        {
            return -1;
        }

        var cycleTicks = 0L;

        foreach (var duration in durations)
        {
            cycleTicks += Math.Max(0, duration.Ticks);
        }

        if (cycleTicks <= 0)
        {
            return 0;
        }

        var playTicks = Math.Max(0, elapsed.Ticks);

        if (playCount != InfinitePlayCount)
        {
            var passes = Math.Max(1, playCount);
            var totalTicks = cycleTicks > long.MaxValue / passes
                ? long.MaxValue
                : cycleTicks * passes;

            if (playTicks >= totalTicks)
            {
                return -1;
            }
        }

        var position = playTicks % cycleTicks;
        var boundary = 0L;

        for (var frame = 0; frame < durations.Count; frame++)
        {
            boundary += Math.Max(0, durations[frame].Ticks);

            if (position < boundary)
            {
                return frame;
            }
        }

        return durations.Count - 1;
    }

    /// <inheritdoc />
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;

        foreach (var frame in Frames)
        {
            frame.Dispose();
        }
    }
}