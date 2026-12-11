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

        // A running import owns the dialog; cancel it and let the user close once it has stopped.
        viewModel.CancelIfRunning();
        e.Cancel = true;
    }
}
