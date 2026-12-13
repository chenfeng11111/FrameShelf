namespace FrameShelf.App.ViewModels;

/// <summary>预览面板播放速度选择器中的一个可选倍速。</summary>
public sealed record PlaybackRateOption(double Rate, string Label)
{
    public override string ToString() => Label;
}
