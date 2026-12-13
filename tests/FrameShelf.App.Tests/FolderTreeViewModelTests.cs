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
    public void NumbersAreSortedByValueAtEveryLevel()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "9", 0),
            new FolderEntry(MediaLocationKind.Library, "10", 0),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "1月"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "2月"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "10月"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "第1章"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "第2章"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("9", "第10章"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 6);

        Assert.Equal(["全部媒体", "9", "10"], tree.Roots.Select(node => node.Label));

        var nine = tree.Roots.Single(node => node.Label == "9");

        Assert.Equal(
            ["1月", "2月", "10月", "第1章", "第2章", "第10章"],
            nine.Children.Select(node => node.Label));
    }

    [Fact]
    public void ReferencedFolderRootsAreSortedAsWell()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Referenced, @"D:\照片", 1),
            new FolderEntry(MediaLocationKind.Referenced, @"C:\照片", 1)
        };

        var tree = new FolderTreeViewModel();

        tree.Load(folders, 2);

        var externalRoot = tree.Roots.Single(node => node.Label == "外部引用");

        Assert.Equal(["C:", "D:"], externalRoot.Children.Select(node => node.Label));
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

    [Fact]
    public void ManualOrderOnlyAppliesToTheTopLevelFolders()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "beta", 1),
            new FolderEntry(MediaLocationKind.Library, "Alpha", 1),
            new FolderEntry(MediaLocationKind.Library, "gamma", 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("beta", "zulu"), 1),
            new FolderEntry(MediaLocationKind.Library, Path.Combine("beta", "Alpha"), 1)
        };

        var tree = new FolderTreeViewModel();

        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["gamma", "beta"]));
        tree.Load(folders, 5, ["Alpha", "beta", "gamma", Path.Combine("beta", "Alpha"), Path.Combine("beta", "zulu")]);

        // Recorded folders first in their recorded order; a folder without a recorded position is
        // appended in name order. Subfolders are still sorted by name.
        Assert.Equal(["全部媒体", "gamma", "beta", "Alpha"], tree.Roots.Select(node => node.Label));
        Assert.Equal(
            ["Alpha", "zulu"],
            tree.Roots.Single(node => node.Label == "beta").Children.Select(node => node.Label));
    }

    [Fact]
    public void PinningMovesTheFolderToTheTopAndKeepsTheOtherOrder()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
            new FolderEntry(MediaLocationKind.Library, "beta", 0),
            new FolderEntry(MediaLocationKind.Library, "gamma", 0)
        };

        var tree = new FolderTreeViewModel();
        tree.Load(folders, 0);

        Assert.True(tree.HasFolders);
        Assert.Equal(["全部媒体", "Alpha", "beta", "gamma"], tree.Roots.Select(node => node.Label));

        var order = tree.PinToTop("gamma");

        Assert.Equal(["gamma", "Alpha", "beta"], order);
        Assert.Equal(FolderSortMode.Manual, tree.SortMode);
        Assert.Equal(["全部媒体", "gamma", "Alpha", "beta"], tree.Roots.Select(node => node.Label));

        // Pinning the folder that is already on top changes nothing else.
        tree.PinToTop("gamma");
        Assert.Equal(["gamma", "Alpha", "beta"], tree.Roots.Skip(1).Select(node => node.Label));
    }

    [Fact]
    public void PinningKeepsTheManualOrderOfTheRestOfTheFolders()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
            new FolderEntry(MediaLocationKind.Library, "beta", 0),
            new FolderEntry(MediaLocationKind.Library, "gamma", 0)
        };

        var tree = new FolderTreeViewModel();
        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["beta", "Alpha"]));
        tree.Load(folders, 0);

        Assert.Equal(["全部媒体", "beta", "Alpha", "gamma"], tree.Roots.Select(node => node.Label));

        // "gamma" was not recorded and sat at the end; pinning it keeps the recorded pair in order.
        tree.PinToTop("gamma");

        Assert.Equal(["gamma", "beta", "Alpha"], tree.ManualOrder);
        Assert.Equal(["全部媒体", "gamma", "beta", "Alpha"], tree.Roots.Select(node => node.Label));
    }

    [Fact]
    public void SwitchingToTheNameOrderAndBackRestoresTheManualOrder()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
            new FolderEntry(MediaLocationKind.Library, "beta", 0),
            new FolderEntry(MediaLocationKind.Library, "gamma", 0)
        };

        var tree = new FolderTreeViewModel();
        tree.Load(folders, 0);
        tree.PinToTop("gamma");

        tree.SetSortMode(FolderSortMode.Name);

        Assert.Equal(["全部媒体", "Alpha", "beta", "gamma"], tree.Roots.Select(node => node.Label));
        Assert.Equal(["gamma", "Alpha", "beta"], tree.ManualOrder);

        tree.SetSortMode(FolderSortMode.Manual);

        Assert.Equal(["全部媒体", "gamma", "Alpha", "beta"], tree.Roots.Select(node => node.Label));

        // A reload (import, rename, refresh...) keeps the manual order as well.
        tree.Load(folders, 0);

        Assert.Equal(["全部媒体", "gamma", "Alpha", "beta"], tree.Roots.Select(node => node.Label));
    }

    [Fact]
    public void RenamingARecordedFolderKeepsItsPosition()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
            new FolderEntry(MediaLocationKind.Library, "beta", 0),
            new FolderEntry(MediaLocationKind.Library, "gamma", 0)
        };

        var tree = new FolderTreeViewModel();
        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["gamma", "beta"]));
        tree.Load(folders, 0);

        Assert.Equal(["全部媒体", "gamma", "beta", "Alpha"], tree.Roots.Select(node => node.Label));

        // "zzz" would be the last folder in the name order; the recorded position is kept instead.
        tree.RenameInManualOrder("gamma", "zzz");
        tree.Load(
            [
                new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
                new FolderEntry(MediaLocationKind.Library, "beta", 0),
                new FolderEntry(MediaLocationKind.Library, "zzz", 0)
            ],
            0);

        Assert.Equal(["全部媒体", "zzz", "beta", "Alpha"], tree.Roots.Select(node => node.Label));
    }

    [Fact]
    public void DeletingAFolderDropsItFromTheManualOrder()
    {
        var tree = new FolderTreeViewModel();
        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["gamma", "beta", "Alpha"]));

        tree.RemoveFromManualOrder("gamma");
        tree.Load(
            [
                new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
                new FolderEntry(MediaLocationKind.Library, "beta", 0)
            ],
            0);

        Assert.Equal(["beta", "Alpha"], tree.ManualOrder);
        Assert.Equal(["全部媒体", "beta", "Alpha"], tree.Roots.Select(node => node.Label));
    }

    [Fact]
    public void ManualOrderIgnoresFoldersThatAreNoLongerThere()
    {
        var tree = new FolderTreeViewModel();
        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["gone", "beta"]));

        tree.Load(
            [
                new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
                new FolderEntry(MediaLocationKind.Library, "beta", 0)
            ],
            0);

        Assert.Equal(["全部媒体", "beta", "Alpha"], tree.Roots.Select(node => node.Label));
    }

    [Fact]
    public void ResetReturnsToTheNameOrder()
    {
        var tree = new FolderTreeViewModel();
        tree.RestoreOrder(new FolderOrderState(FolderSortMode.Manual, ["beta", "Alpha"]));
        tree.Load(
            [
                new FolderEntry(MediaLocationKind.Library, "Alpha", 0),
                new FolderEntry(MediaLocationKind.Library, "beta", 0)
            ],
            0);

        Assert.Equal(["全部媒体", "beta", "Alpha"], tree.Roots.Select(node => node.Label));

        tree.Reset();

        Assert.Empty(tree.Roots);
        Assert.False(tree.HasFolders);
        Assert.Equal(FolderSortMode.Name, tree.SortMode);
        Assert.Empty(tree.ManualOrder);
    }

    [Fact]
    public void RevealingAFolderAsksTheViewToScrollToIt()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("a", "b"), 1)
        };

        var tree = new FolderTreeViewModel();
        var folderChanged = false;
        FolderNodeViewModel? revealed = null;

        tree.Initialize((_, _) => folderChanged = true);
        tree.RevealRequested += node => revealed = node;
        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);

        tree.SelectFolder(MediaLocationKind.Library, Path.Combine("a", "b"), notify: false, reveal: true);

        Assert.Equal(Path.Combine("a", "b"), revealed?.Folder);
        Assert.Equal(Path.Combine("a", "b"), tree.SelectedFolder);
        Assert.True(tree.Roots.Single(node => node.Label == "a").IsExpanded);

        // The browser filter is applied by the caller, not by the tree: the media view model already
        // knows the folder and a second query would fight the reload it started.
        Assert.False(folderChanged);
    }

    [Fact]
    public void SelectingAFolderWithoutARevealLeavesTheTreeWhereItIs()
    {
        var folders = new[]
        {
            new FolderEntry(MediaLocationKind.Library, Path.Combine("a", "b"), 1)
        };

        var tree = new FolderTreeViewModel();
        FolderNodeViewModel? revealed = null;

        tree.RevealRequested += node => revealed = node;
        tree.Load(folders, 1, ["a", Path.Combine("a", "b")]);

        tree.SelectLibraryFolder(Path.Combine("a", "b"), notify: false);

        Assert.Null(revealed);
        Assert.Equal(Path.Combine("a", "b"), tree.SelectedFolder);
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
