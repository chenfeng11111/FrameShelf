using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class MetadataIndexRulesTests
{
    [Fact]
    public void DurationSortReadsTheSelectedFolder()
    {
        var scope = MetadataIndexRules.ResolveScope(
            MediaSortField.Duration,
            MediaLocationKind.Library,
            @"2024\trip");

        Assert.True(scope.HasValue);
        Assert.Equal((MediaLocationKind.Library, @"2024\trip"), scope.GetValueOrDefault());
    }

    [Fact]
    public void DurationSortReadsReferencedFolders()
    {
        var scope = MetadataIndexRules.ResolveScope(
            MediaSortField.Duration,
            MediaLocationKind.Referenced,
            @"D:\media");

        Assert.True(scope.HasValue);
        Assert.Equal((MediaLocationKind.Referenced, @"D:\media"), scope.GetValueOrDefault());
    }

    [Theory]
    [InlineData(MediaSortField.FileName)]
    [InlineData(MediaSortField.Size)]
    [InlineData(MediaSortField.LastWriteTime)]
    [InlineData(MediaSortField.Rating)]
    [InlineData(MediaSortField.ImportedAt)]
    [InlineData(MediaSortField.Random)]
    public void OtherSortsReadNothing(MediaSortField sortField) =>
        Assert.Null(MetadataIndexRules.ResolveScope(sortField, MediaLocationKind.Library, "clips"));

    [Fact]
    public void AggregateNodesReadNothing() =>
        Assert.Null(MetadataIndexRules.ResolveScope(MediaSortField.Duration, null, null));

    [Fact]
    public void NodeWithoutFolderReadsNothing() =>
        Assert.Null(MetadataIndexRules.ResolveScope(MediaSortField.Duration, MediaLocationKind.Referenced, null));

    [Fact]
    public void EmptyFolderReadsNothing() =>
        Assert.Null(MetadataIndexRules.ResolveScope(MediaSortField.Duration, MediaLocationKind.Library, string.Empty));
}
