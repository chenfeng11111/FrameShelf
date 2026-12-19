using System.Windows;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class NewLibraryDialog : Window
{
    public NewLibraryDialog()
    {
        InitializeComponent();
    }

    private void Create_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is NewLibraryDialogViewModel viewModel && viewModel.TryAccept())
        {
            DialogResult = true;
        }
        else if (DataContext is NewLibraryDialogViewModel failed)
        {
            failed.ErrorText ??= "无法创建资源库，请检查输入。";
        }
    }
}
