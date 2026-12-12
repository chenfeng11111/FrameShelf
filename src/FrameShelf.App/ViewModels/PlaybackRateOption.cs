namespace FrameShelf.App.ViewModels;

/// <summary>One selectable speed in the playback speed selector of the preview panel.</summary>
public sealed record PlaybackRateOption(double Rate, string Label)
{
    public override string ToString() => Label;
}
