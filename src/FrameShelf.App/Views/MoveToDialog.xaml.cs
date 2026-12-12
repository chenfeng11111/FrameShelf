using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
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
            || viewModel.SelectedNode is not { } selected
            || FindContainer(FolderTree, selected) is not { } container
            || FindDescendant<ScrollViewer>(FolderTree) is not { } scrollViewer)
        {
            return;
        }

        _selectionShown = true;

        var top = container.TranslatePoint(new Point(0, 0), scrollViewer).Y;

        // A folder that the list already shows is left where it is; otherwise it is centered so that
        // its neighboring folders stay visible above and below it.
        if (top >= 0 && top + container.ActualHeight <= scrollViewer.ViewportHeight)
        {
            return;
        }

        var contentTop = top + scrollViewer.VerticalOffset;
        var centered = contentTop - ((scrollViewer.ViewportHeight - container.ActualHeight) / 2);

        scrollViewer.ScrollToVerticalOffset(Math.Max(0, centered));
    }

    private void Move_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is MoveToDialogViewModel viewModel && viewModel.TryAccept())
        {
            DialogResult = true;
        }
    }

    /// <summary>Finds the container of <paramref name="item"/> below <paramref name="parent"/>.</summary>
    private static TreeViewItem? FindContainer(ItemsControl parent, object item)
    {
        if (parent.ItemContainerGenerator.ContainerFromItem(item) is TreeViewItem match)
        {
            return match;
        }

        foreach (var child in parent.Items)
        {
            if (parent.ItemContainerGenerator.ContainerFromItem(child) is not TreeViewItem container)
            {
                continue;
            }

            if (FindContainer(container, item) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }

    /// <summary>Finds the first descendant of <typeparamref name="T"/> in the visual tree.</summary>
    private static T? FindDescendant<T>(DependencyObject parent)
        where T : DependencyObject
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);

            if (child is T match)
            {
                return match;
            }

            if (FindDescendant<T>(child) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }
}