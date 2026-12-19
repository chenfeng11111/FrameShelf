using System.ComponentModel;
using System.Windows;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class ImportDialog : Window
{
    public ImportDialog()
    {
        InitializeComponent();
    }

    private void Window_Closing(object? sender, CancelEventArgs e)
    {
        if (DataContext is not ImportDialogViewModel viewModel || !viewModel.IsRunning)
        {
            return;
        }

        // 正在进行的导入独占该弹窗；先取消它，等它停止后再让用户关闭。
        viewModel.CancelIfRunning();
        e.Cancel = true;
    }
}
