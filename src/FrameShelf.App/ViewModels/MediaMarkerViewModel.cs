using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 当前视频的一个进度标记：预览面板中的标记块，以及它在跳转条上的圆点。
/// 位置以毫秒为单位存储；视频时长确定后，由 <see cref="Fraction"/> 将其映射到跳转条上。
/// </summary>
public sealed partial class MediaMarkerViewModel : ObservableObject
{
    private long _durationMs;

    /// <summary>创建标记块；视频时长未知时 <paramref name="durationMs"/> 为 0。</summary>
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

    /// <summary>相对视频起点的位置，单位为毫秒。</summary>
    public long PositionMs { get; }

    /// <summary>格式化后的位置，例如 <c>01:23</c> 或 <c>1:02:03</c>。</summary>
    public string TimeText => FormatHelpers.FormatTime(PositionMs);

    /// <summary>相对于视频时长的位置，取值范围为 0 到 1。</summary>
    public double Fraction =>
        _durationMs > 0 ? Math.Clamp(PositionMs / (double)_durationMs, 0, 1) : 0;

    [ObservableProperty]
    private string _note = string.Empty;

    /// <summary>当标记带有备注时为 true；此时标记块会在时间旁显示该备注。</summary>
    public bool HasNote => Note.Length > 0;

    /// <summary>标记块以及跳转条上圆点的提示文本。</summary>
    public string ToolTip => HasNote
        ? $"{TimeText}  {Note}\n点击跳转到 {TimeText}"
        : $"点击跳转到 {TimeText}";

    /// <summary>
    /// 更新已知的视频时长，使 <see cref="Fraction"/> 能把标记正确放到跳转条上；
    /// 播放器只有在该媒体打开后才会报告其时长。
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