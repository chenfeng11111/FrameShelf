using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewShowTests
{
    [Fact]
    public void ARecordRebuiltForTheSameMediaIsTheSameMedia()
    {
        var library = new Library(@"C:\Frames\Test", "Test");
        var shown = TestRecords.Library(Path.Combine("旅行", "a.mp4"), "a.mp4", kind: MediaKind.Video, id: 7);
        var reloaded = TestRecords.Library(Path.Combine("旅行", "a.mp4"), "a.mp4", kind: MediaKind.Video, id: 7);

        // Every browser reload builds new record objects for the same rows.
        Assert.NotSame(shown, reloaded);
        Assert.True(PreviewViewModel.IsSameMedia(library, reloaded, library, shown));
    }

    [Fact]
    public void AnotherFileOrAnotherLibraryIsNotTheSameMedia()
    {
        var library = new Library(@"C:\Frames\Test", "Test");
        var otherLibrary = new Library(@"C:\Frames\Other", "Other");
        var shown = TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video, id: 7);

        Assert.False(PreviewViewModel.IsSameMedia(
            library,
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video, id: 7),
            library,
            shown));

        Assert.False(PreviewViewModel.IsSameMedia(
            library,
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video, id: 8),
            library,
            shown));

        Assert.False(PreviewViewModel.IsSameMedia(otherLibrary, shown, library, shown));

        // A renamed file keeps its id, but the media behind it changed.
        Assert.False(PreviewViewModel.IsSameMedia(
            library,
            TestRecords.Library("renamed.mp4", "renamed.mp4", kind: MediaKind.Video, id: 7),
            library,
            shown));
    }

    [Fact]
    public void NothingIsShownAndNothingIsAskedFor()
    {
        var library = new Library(@"C:\Frames\Test", "Test");

        Assert.True(PreviewViewModel.IsSameMedia(null, null, null, null));
        Assert.False(PreviewViewModel.IsSameMedia(library, null, library, TestRecords.Library("a.jpg", "a.jpg")));
        Assert.False(PreviewViewModel.IsSameMedia(library, TestRecords.Library("a.jpg", "a.jpg"), library, null));

        // Clearing the panel is a change when a library was showing media.
        Assert.False(PreviewViewModel.IsSameMedia(null, null, library, null));
    }
}