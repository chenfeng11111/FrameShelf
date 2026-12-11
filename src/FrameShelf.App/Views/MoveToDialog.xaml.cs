using System.Windows;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class MoveToDialog : Window
{
    public MoveToDialog()
    {
        InitializeComponent();
    }

    private void Move_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is MoveToDialogViewModel viewModel && viewModel.TryAccept())
        {
            DialogResult = true;
        }
    }
}
