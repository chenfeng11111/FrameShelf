using System.Windows;
using FrameShelf.App.Helpers;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

/// <summary>
/// The "move to" picker. The view model preselects the folder that holds the files being moved; this
/// class scrolls the tree down to it once the window is rendered, because a tree that is filled before
/// it is shown does not scroll to its selected item on its own.
/// </summary>
public partial class MoveToDialog : Window
{
    /// <summary>True once the tree has been scrolled to the preselected folder.</summary>
    private bool _selectionShown;

    public MoveToDialog()
    {
        InitializeComponent();
        ContentRendered += OnContentRendered;
    }

    /// <summary>
    /// Brings the preselected folder into view. The first layout pass is over when the content is
    /// rendered, so the containers of the opened path exist and can be measured against the viewport.
    /// </summary>
    private void OnContentRendered(object? sender, EventArgs e)
    {
        if (_selectionShown
            || DataContext is not MoveToDialogViewModel viewModel
            || viewModel.SelectedNode is not { } selected)
        {
            return;
        }

        _selectionShown = true;
        TreeScroll.Center(FolderTree, selected);
    }

    private void Move_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is MoveToDialogViewModel viewModel && viewModel.TryAccept())
        {
            DialogResult = true;
        }
    }
}
