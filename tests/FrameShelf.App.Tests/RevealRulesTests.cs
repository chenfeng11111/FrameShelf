using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class RevealRulesTests
{
    [Fact]
    public void AFileInASubfolderIsLocatedInThatFolder()
    {
        var record = TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg");

        var (kind, folder) = RevealRules.Target(record);

        Assert.Equal(MediaLocationKind.Library, kind);
        Assert.Equal("旅行", folder);
        Assert.True(RevealRules.CanReveal(record));
        Assert.Equal("旅行", RevealRules.FolderLabel(record));
    }

    [Fact]
    public void AFileInTheLibraryRootCannotBeLocated()
    {
        // "全部媒体" is the node that shows the media stored in the library root, mixed with every
        // other folder, so there is no node to jump to.
        var record = TestRecords.Library("root.jpg", "root.jpg");

        var (kind, folder) = RevealRules.Target(record);

        Assert.Null(kind);
        Assert.Null(folder);
        Assert.False(RevealRules.CanReveal(record));
        Assert.Equal("资源库根目录", RevealRules.FolderLabel(record));
    }

    [Fact]
    public void AReferencedFileIsLocatedInItsAbsoluteFolder()
    {
        var record = TestRecords.Referenced(@"D:\照片\a.jpg");

        var (kind, folder) = RevealRules.Target(record);

        Assert.Equal(MediaLocationKind.Referenced, kind);
        Assert.Equal(@"D:\照片", folder);
        Assert.True(RevealRules.CanReveal(record));
        Assert.Equal(@"D:\照片", RevealRules.FolderLabel(record));
    }

    [Fact]
    public void AFolderIsNamedByItsRelativePathSoThatItCanBeFoundInTheTree()
    {
        var record = TestRecords.Library(Path.Combine("旅行", "2024", "第一天", "a.jpg"), "a.jpg");

        Assert.Equal(@"旅行\2024\第一天", RevealRules.FolderLabel(record));
    }
}
