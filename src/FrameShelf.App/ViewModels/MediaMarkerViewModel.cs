using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One progress marker of the shown video: the chip in the preview panel and its dot on the seek
/// bar. The position is stored in milliseconds; <see cref="Fraction"/> maps it onto the seek bar
/// once the length of the video is known.
/// </summary>
public sealed partial class MediaMarkerViewModel : ObservableObject
{
    private long _durationMs;

    /// <summary>Creates the marker chip; <paramref name="durationMs"/> is 0 while the length is unknown.</summary>
    public MediaMarkerViewModel(MediaMarker marker, long durationMs)
    {
        ArgumentNullException.ThrowIfNull(marker);

        Id = marker.Id;
        MediaId = marker.MediaId;
        PositionMs = marker.PositionMs;
        Note = marker.Note ?? string.Empty;
        _durationMs = Math.Max(0, durationMs);
    }

    public long Id { get; }

    public long MediaId { get; }

    /// <summary>Position in milliseconds from the start of the video.</summary>
    public long PositionMs { get; }

    /// <summary>Formatted position, for example <c>01:23</c> or <c>1:02:03</c>.</summary>
    public string TimeText => FormatHelpers.FormatTime(PositionMs);

    /// <summary>Position relative to the length of the video, in the range 0 to 1.</summary>
    public double Fraction =>
        _durationMs > 0 ? Math.Clamp(PositionMs / (double)_durationMs, 0, 1) : 0;

    [ObservableProperty]
    private string _note = string.Empty;

    /// <summary>True when the marker carries a note; the chip then shows it next to the time.</summary>
    public bool HasNote => Note.Length > 0;

    /// <summary>Tooltip of the chip and of the dot on the seek bar.</summary>
    public string ToolTip => HasNote
        ? $"{TimeText}  {Note}\n点击跳转到 {TimeText}"
        : $"点击跳转到 {TimeText}";

    /// <summary>
    /// Updates the known length of the video so that <see cref="Fraction"/> places the marker
    /// correctly on the seek bar; the player reports its length only after the media opened.
    /// </summary>
    public void UpdateDuration(long durationMs)
    {
        var normalized = Math.Max(0, durationMs);

        if (normalized == _durationMs)
        {
            return;
        }

        _durationMs = normalized;
        OnPropertyChanged(nameof(Fraction));
    }

    partial void OnNoteChanged(string value)
    {
        OnPropertyChanged(nameof(HasNote));
        OnPropertyChanged(nameof(ToolTip));
    }
}