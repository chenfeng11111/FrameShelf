using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using FrameShelf.App.Models;

namespace FrameShelf.App.Views;

public partial class RatingNoteDialog : Window
{
    public RatingNoteDialog(string initialValue)
    {
        InitializeComponent();

        ValueBox.MaxLength = RatingNoteRules.MaxLength;
        ValueBox.Text = initialValue ?? string.Empty;
        Value = ValueBox.Text;
        UpdateCount();

        Loaded += (_, _) =>
        {
            ValueBox.Focus();
            ValueBox.CaretIndex = ValueBox.Text.Length;
        };
    }

    /// <summary>The note entered by the user.</summary>
    public string Value { get; private set; }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Value = ValueBox.Text;
        DialogResult = true;
    }

    private void ValueBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        Value = ValueBox.Text;
        UpdateCount();
    }

    /// <summary>
    /// Enter inserts a newline in the multiline note, so saving is also offered on Ctrl+Enter.
    /// </summary>
    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Enter || (Keyboard.Modifiers & ModifierKeys.Control) == 0)
        {
            return;
        }

        Value = ValueBox.Text;
        DialogResult = true;
        e.Handled = true;
    }

    private void UpdateCount()
    {
        if (CountText is not null)
        {
            CountText.Text = $"{ValueBox.Text.Length} / {RatingNoteRules.MaxLength}";
        }
    }
}
