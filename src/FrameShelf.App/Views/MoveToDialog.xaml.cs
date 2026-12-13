using System.Windows;
using FrameShelf.App.Helpers;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

/// <summary>
/// 「移动到」选择框。视图模型会预先选中承载待移动文件的文件夹；本类在窗口渲染完成后把文件夹树
/// 滚动到该处，因为在显示之前就已填充好的树不会自己滚动到选中项。
/// </summary>
public partial class MoveToDialog : Window
{
    /// <summary>文件夹树已滚动到预选文件夹后为 true。</summary>
    private bool _selectionShown;

    public MoveToDialog()
    {
        InitializeComponent();
        ContentRendered += OnContentRendered;
    }

    /// <summary>
    /// 把预选文件夹带入视野。内容渲染完成时第一次布局过程已经结束，因此已展开路径上的容器都已
    /// 存在，可以对照视口进行测量。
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
