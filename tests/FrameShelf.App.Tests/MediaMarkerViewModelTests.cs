using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class MediaMarkerViewModelTests
{
    [Theory]
    [InlineData(0, "00:00")]
    [InlineData(9_000, "00:09")]
    [InlineData(65_000, "01:05")]
    [InlineData(3_725_000, "1:02:05")]
    public void TheTimeTextUsesThePlaybackFormat(long positionMs, string expected) =>
        Assert.Equal(expected, Create(positionMs).TimeText);

    [Fact]
    public void TheFractionPlacesTheMarkerOnTheSeekBar()
    {
        var marker = Create(30_000, durationMs: 120_000);

        Assert.Equal(0.25, marker.Fraction, 3);

        marker.UpdateDuration(60_000);
        Assert.Equal(0.5, marker.Fraction, 3);
    }

    [Fact]
    public void AnUnknownLengthKeepsTheMarkerAtTheStart()
    {
        var marker = Create(30_000, durationMs: 0);

        Assert.Equal(0, marker.Fraction);
    }

    [Fact]
    public void APositionPastTheEndIsClamped()
    {
        var marker = Create(90_000, durationMs: 60_000);

        Assert.Equal(1, marker.Fraction);
    }

    [Fact]
    public void TheTooltipShowsTheNoteWhenThereIsOne()
    {
        var withNote = Create(65_000, note: "打斗开始");
        var withoutNote = Create(65_000);

        Assert.True(withNote.HasNote);
        Assert.Contains("01:05", withNote.ToolTip, StringComparison.Ordinal);
        Assert.Contains("打斗开始", withNote.ToolTip, StringComparison.Ordinal);

        Assert.False(withoutNote.HasNote);
        Assert.Contains("01:05", withoutNote.ToolTip, StringComparison.Ordinal);
        Assert.DoesNotContain("打斗开始", withoutNote.ToolTip, StringComparison.Ordinal);
    }

    [Fact]
    public void ChangingTheNoteUpdatesTheChipState()
    {
        var marker = Create(10_000);
        var changed = new List<string?>();

        marker.PropertyChanged += (_, e) => changed.Add(e.PropertyName);

        marker.Note = "新备注";

        Assert.True(marker.HasNote);
        Assert.Contains(nameof(MediaMarkerViewModel.HasNote), changed);
        Assert.Contains(nameof(MediaMarkerViewModel.ToolTip), changed);
    }

    private static MediaMarkerViewModel Create(long positionMs, long durationMs = 0, string note = "") =>
        new(
            new MediaMarker
            {
                Id = 1,
                MediaId = 1,
                PositionMs = positionMs,
                Note = note
            },
            durationMs);
}