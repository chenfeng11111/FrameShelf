using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class FolderTreeViewModelTests
{
    [Fact]
    public void FoldersAreSortedByNameAtEveryLevel()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "beta", 1),
            new FolderEntry(MediaLocationKind.Library, "Alpha", 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("beta", "zulu"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("beta", "Alpha"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(
            folders,
            4,
            ["Alpha", "beta", Path.Combine("beta", "Alpha"), Path.Combine("beta", "zulu"), "empty"]);

        Assert.Equal(
            ["全部媒体", "Alpha", "beta", "empty"],
            tree.Roots.Select(node => node.Label));

        var beta = tree.Roots.Single(node => node.Label == "beta");

        Assert.Equal(["Alpha", "zulu"], beta.Children.Select(node => node.Label));
    }

    [Fact]
    public void TreeStartsCompletelyCollapsed()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("a", "b", "c"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 1, ["a", Path.Combine("a", "b"), Path.Combine("a", "b", "c")]);

        Assert.All(EnumerateNodes(tree.Roots), node => Assert.False(node.IsExpanded));
    }

    [Fact]
    public void CountsCoverOnlyTheMediaStoredInTheFolderItself()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("parent", "child"), 3)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 3, ["parent", Path.Combine("parent", "child")]);

        var parent = tree.Roots.Single(node => node.Folder == "parent");
        var child = parent.Children.Single();

        Assert.Equal(0, parent.Count);
        Assert.Equal(3, child.Count);
        Assert.Equal(3, parent.RecursiveCount);
    }

    [Fact]
    public void ReloadKeepsFoldersTheUserOpened()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("a", "b"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);
        tree.Roots.Single(node => node.Label == "a").IsExpanded = true;

        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);

        Assert.True(tree.Roots.Single(node => node.Label == "a").IsExpanded);
    }

    [Fact]
    public void SelectingANestedFolderOpensItsAncestors()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("a", "b"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);
        tree.SelectLibraryFolder(Path.Combine("a", "b"), notify: false);

        var parent = tree.Roots.Single(node => node.Label == "a");

        Assert.True(parent.IsExpanded);
        Assert.Equal(Path.Combine("a", "b"), tree.SelectedFolder);

        // A reload restores the selection and reopens the path to it.
        parent.IsExpanded = false;
        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);

        Assert.Equal(Path.Combine("a", "b"), tree.SelectedFolder);
        Assert.True(tree.Roots.Single(node => node.Label == "a").IsExpanded);
    }

    private static IEnumerable<FolderNodeViewModel> EnumerateNodes(IEnumerable<FolderNodeViewModel> nodes)
    {
        foreach (var node in nodes)
        {
            yield return node;

            foreach (var child in EnumerateNodes(node.Children))
            {
                yield return child;
            }
        }
    }
}
