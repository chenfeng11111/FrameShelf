using System.IO;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class MoveToDialogViewModelTests
{
    [Fact]
    public void FoldersAreSortedByNameAtEveryLevel()
    {
        var dialog = new MoveToDialogViewModel(
            ["beta", "Alpha", Path.Combine("beta", "zulu"), Path.Combine("beta", "Alpha"), "empty"],
            initialFolder: null);

        var root = Assert.Single(dialog.Roots);

        Assert.Equal(["Alpha", "beta", "empty"], root.Children.Select(node => node.Label));

        var beta = root.Children.Single(node => node.Label == "beta");

        Assert.Equal(["Alpha", "zulu"], beta.Children.Select(node => node.Label));
    }

    [Fact]
    public void SortingIsCaseInsensitiveAndIgnoresTheFullPathOrder()
    {
        // Sorting by path would put "Zulu" before "alpha" because of the ordinal character order.
        var dialog = new MoveToDialogViewModel(["Zulu", "alpha", "Beta"], initialFolder: null);

        var root = Assert.Single(dialog.Roots);

        Assert.Equal(["alpha", "Beta", "Zulu"], root.Children.Select(node => node.Label));
    }

    [Fact]
    public void NumbersAreSortedByValueAtEveryLevel()
    {
        var dialog = new MoveToDialogViewModel(
            [
                "9",
                "10",
                Path.Combine("9", "1月"),
                Path.Combine("9", "2月"),
                Path.Combine("9", "10月")
            ],
            initialFolder: null);

        var root = Assert.Single(dialog.Roots);

        Assert.Equal(["9", "10"], root.Children.Select(node => node.Label));

        var nine = root.Children.Single(node => node.Label == "9");

        Assert.Equal(["1月", "2月", "10月"], nine.Children.Select(node => node.Label));
    }

    [Fact]
    public void TreeOpensCollapsedLikeTheLibraryFolderTree()
    {
        var dialog = new MoveToDialogViewModel(
            ["a", Path.Combine("a", "b"), Path.Combine("a", "b", "c")],
            initialFolder: null);

        var root = Assert.Single(dialog.Roots);

        // The root stays open so that the top-level folders are visible, every folder is collapsed.
        Assert.True(root.IsExpanded);
        Assert.All(EnumerateNodes(root.Children), node => Assert.False(node.IsExpanded));
    }

    [Fact]
    public void PreselectedFolderIsSelectedAndOnlyItsPathIsOpened()
    {
        var folder = Path.Combine("a", "b");
        var dialog = new MoveToDialogViewModel(
            ["a", folder, Path.Combine("a", "b", "c"), "x"],
            folder);

        var root = Assert.Single(dialog.Roots);
        var a = root.Children.Single(node => node.Label == "a");
        var b = a.Children.Single(node => node.Label == "b");
        var x = root.Children.Single(node => node.Label == "x");

        Assert.Equal(folder, dialog.SelectedNode?.Folder);
        Assert.True(b.IsSelected);
        Assert.True(a.IsExpanded);

        // The preselection itself and unrelated folders stay collapsed.
        Assert.False(b.IsExpanded);
        Assert.False(x.IsExpanded);
    }

    [Fact]
    public void UnknownOrMissingInitialFolderFallsBackToTheLibraryRoot()
    {
        var dialog = new MoveToDialogViewModel(["a"], Path.Combine("missing", "folder"));

        var root = Assert.Single(dialog.Roots);

        Assert.Same(root, dialog.SelectedNode);
        Assert.Null(dialog.SelectedNode?.Folder);
        Assert.True(dialog.TryAccept());
        Assert.Null(dialog.Result?.TargetFolder);
    }

    [Fact]
    public void FilesAtTheLibraryRootPreselectTheRootNode()
    {
        // Files stored directly in the library have an empty folder; the picker opens at the root.
        var dialog = new MoveToDialogViewModel(["a"], string.Empty);

        var root = Assert.Single(dialog.Roots);

        Assert.Same(root, dialog.SelectedNode);
    }

    [Fact]
    public void SourceFolderIsTheFolderOfTheFiles()
    {
        var first = TestRecords.Library(Path.Combine("a", "one.jpg"), "one.jpg");
        var second = TestRecords.Library(Path.Combine("b", "two.jpg"), "two.jpg");

        Assert.Equal("a", MoveToDialogViewModel.SourceFolder([first, second], primary: null));
        Assert.Equal("b", MoveToDialogViewModel.SourceFolder([first, second], second));
    }

    [Fact]
    public void SourceFolderIgnoresAPrimaryThatIsNotPartOfTheMovedFiles()
    {
        // The primary selection can be an external reference, which is skipped by the move.
        var moved = TestRecords.Library(Path.Combine("a", "one.jpg"), "one.jpg");
        var referenced = TestRecords.Referenced(@"C:\Elsewhere\two.jpg");

        Assert.Equal("a", MoveToDialogViewModel.SourceFolder([moved], referenced));
    }

    [Fact]
    public void SourceFolderOfAnEmptySelectionIsUnknown()
    {
        Assert.Null(MoveToDialogViewModel.SourceFolder([], primary: null));
    }

    [Fact]
    public void AcceptReturnsTheFolderTheUserSelected()
    {
        var dialog = new MoveToDialogViewModel(["a", Path.Combine("a", "b")], initialFolder: null);
        var root = Assert.Single(dialog.Roots);
        var a = root.Children.Single(node => node.Label == "a");
        var b = a.Children.Single();

        // The tree view selects a node by setting IsSelected, which is what the dialog accepts.
        a.IsSelected = false;
        b.IsSelected = true;

        Assert.True(dialog.TryAccept());
        Assert.Equal(Path.Combine("a", "b"), dialog.Result?.TargetFolder);
        Assert.Null(dialog.ErrorText);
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
