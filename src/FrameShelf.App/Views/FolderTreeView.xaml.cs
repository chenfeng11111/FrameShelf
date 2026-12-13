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
    /// 把文件夹树滚动到从树外选中的文件夹，例如用户要求定位的媒体文件所在的文件夹。该文件夹的
    /// 各级父项刚刚被展开，因此它们的容器要到下一次布局过程之后才存在；滚动会等到那时再执行。
    /// </summary>
    private void OnRevealRequested(FolderNodeViewModel node) =>
        Dispatcher.BeginInvoke(
            new Action(() => TreeScroll.Center(FolderTree, node)),
            DispatcherPriority.Loaded);

    /// <summary>
    /// 右键会打开指针所在文件夹的右键菜单，因此先选中该项；菜单命令作用于选中的文件夹。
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
