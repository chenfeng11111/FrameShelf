using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using FrameShelf.App.Helpers;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class FolderTreeView : UserControl
{
    private FolderTreeViewModel? _tree;

    public FolderTreeView()
    {
        InitializeComponent();
        DataContextChanged += OnDataContextChanged;
        Unloaded += OnUnloaded;
    }

    private void OnDataContextChanged(object sender, DependencyPropertyChangedEventArgs e)
    {
        if (_tree is not null)
        {
            _tree.RevealRequested -= OnRevealRequested;
        }

        _tree = DataContext as FolderTreeViewModel;

        if (_tree is not null)
        {
            _tree.RevealRequested += OnRevealRequested;
        }
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (_tree is not null)
        {
            _tree.RevealRequested -= OnRevealRequested;
        }
    }

    /// <summary>
    /// Scrolls the tree to a folder that was selected from outside it, for example the folder of the
    /// media item the user asked to locate. The ancestors of that folder were expanded just before, so
    /// their containers only exist after the next layout pass; the scroll waits for it.
    /// </summary>
    private void OnRevealRequested(FolderNodeViewModel node) =>
        Dispatcher.BeginInvoke(
            new Action(() => TreeScroll.Center(FolderTree, node)),
            DispatcherPriority.Loaded);

    /// <summary>
    /// A right click opens the context menu of the folder under the pointer, so that item is
    /// selected first; the menu commands act on the selected folder.
    /// </summary>
    private void Tree_PreviewMouseRightButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.OriginalSource is not DependencyObject source)
        {
            return;
        }

        for (var current = source; current is not null; current = GetParent(current))
        {
            if (current is TreeViewItem item)
            {
                item.IsSelected = true;
                return;
            }

            if (current is TreeView)
            {
                return;
            }
        }
    }

    private static DependencyObject? GetParent(DependencyObject element) =>
        element is Visual
            ? VisualTreeHelper.GetParent(element)
            : LogicalTreeHelper.GetParent(element);
}
