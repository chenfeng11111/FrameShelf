using System.Windows;

namespace FrameShelf.App.Views;

public partial class TextPromptDialog : Window
{
    public TextPromptDialog(string title, string label, string initialValue)
    {
        InitializeComponent();

        Title = title;
        TitleText.Text = title;
        LabelText.Text = label;
        ValueBox.Text = initialValue ?? string.Empty;
        Value = ValueBox.Text;

        Loaded += (_, _) =>
        {
            ValueBox.Focus();
            ValueBox.SelectAll();
        };
    }

    /// <summary>The text entered by the user.</summary>
    public string Value { get; private set; }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Value = ValueBox.Text;
        DialogResult = true;
    }

    private void ValueBox_TextChanged(object sender, System.Windows.Controls.TextChangedEventArgs e) =>
        Value = ValueBox.Text;
}
