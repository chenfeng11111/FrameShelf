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

        // 重新加载会恢复选中项，并重新展开通向它的路径。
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

        // 已记录的文件夹按记录顺序排在前；没有记录位置的文件夹按名称顺序
        // 追加在后。子文件夹仍按名称排序。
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

        // 置顶已经在顶部的文件夹不会改变其他任何顺序。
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

        // 「gamma」没有记录位置，原本排在末尾；把它置顶后，已记录的两个文件夹仍保持原有顺序。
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

        // 重新加载（导入、重命名、刷新……）同样会保留手动顺序。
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

        // 「zzz」在名称顺序里会排在最后；这里改为保留它已记录的位置。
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

        // 浏览区的筛选由调用方应用，文件夹树并不负责：媒体视图模型已经知道
        // 该文件夹，再发一次查询会与它刚发起的重新加载相互冲突。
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
