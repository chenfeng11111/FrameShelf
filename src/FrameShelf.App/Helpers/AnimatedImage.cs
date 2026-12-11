using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// An animated image decoded into complete frames. The preview panel plays the frames on a timer;
/// this type owns the bitmaps and answers which frame belongs to a point in time, so the timing can
/// be tested without a decoder.
/// </summary>
internal sealed class AnimatedImage : IDisposable
{
    /// <summary>Play count of animations that repeat forever.</summary>
    public const int InfinitePlayCount = int.MaxValue;

    /// <summary>Frame delays below this value are replaced by <see cref="ShortFrameMilliseconds"/>.</summary>
    public const int MinimumFrameMilliseconds = 20;

    /// <summary>Duration used for frames whose delay is missing or too short; browsers do the same.</summary>
    public const int ShortFrameMilliseconds = 100;

    /// <summary>Longest frame delay that is accepted; malformed files can claim hours.</summary>
    public const int MaximumFrameMilliseconds = 60_000;

    private bool _disposed;

    /// <summary>Creates an animation from equally many frames and durations.</summary>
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

    /// <summary>Complete frames; each one already contains the composition of its predecessors.</summary>
    public IReadOnlyList<SKBitmap> Frames { get; }

    /// <summary>How long each frame stays visible.</summary>
    public IReadOnlyList<TimeSpan> Durations { get; }

    /// <summary>How often the frames are played; <see cref="InfinitePlayCount"/> means forever.</summary>
    public int PlayCount { get; }

    /// <summary>Orientation encoded in the image; the preview applies it when drawing a frame.</summary>
    public SKEncodedOrigin Origin { get; }

    /// <summary>Duration of one pass through all frames.</summary>
    public TimeSpan CycleDuration { get; }

    /// <summary>Converts a GIF frame delay in milliseconds into a playable duration.</summary>
    public static TimeSpan NormalizeDuration(int milliseconds)
    {
        if (milliseconds < MinimumFrameMilliseconds)
        {
            return TimeSpan.FromMilliseconds(ShortFrameMilliseconds);
        }

        return TimeSpan.FromMilliseconds(Math.Min(milliseconds, MaximumFrameMilliseconds));
    }

    /// <summary>
    /// Returns the frame that is visible after the given play time, or -1 when a finite animation
    /// has played all of its passes.
    /// </summary>
    public int GetFrameIndex(TimeSpan elapsed) => GetFrameIndex(Durations, PlayCount, elapsed);

    /// <summary>Start of the given frame inside one pass; the frame count itself yields the cycle length.</summary>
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
    /// Returns the frame that is visible after the given play time for a list of durations and a
    /// play count; -1 means the finite animation is over.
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