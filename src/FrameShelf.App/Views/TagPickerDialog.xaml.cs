using System.Windows;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class TagPickerDialog : Window
{
    public TagPickerDialog()
    {
        InitializeComponent();

        Loaded += (_, _) => SearchBox.Focus();
    }

    private void Add_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is TagPickerDialogViewModel viewModel && viewModel.TryAccept())
        {
            DialogResult = true;
        }
    }
}