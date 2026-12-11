using System.Windows;
using System.Windows.Threading;
using FrameShelf.App.ViewModels;
using FrameShelf.App.Views;

namespace FrameShelf.App;

public partial class App : Application
{
    private AppServices? _services;

    protected override async void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);

        DispatcherUnhandledException += OnDispatcherUnhandledException;

        _services = new AppServices();

        var viewModel = new MainViewModel(_services);

        MainWindow = new MainWindow
        {
            DataContext = viewModel
        };

        MainWindow.Show();

        // Supports "FrameShelf.exe --library <path>" to open a library directly.
        await viewModel.InitializeAsync(e.Args);
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _services?.Dispose();
        base.OnExit(e);
    }

    private void OnDispatcherUnhandledException(object sender, DispatcherUnhandledExceptionEventArgs e)
    {
        MessageBox.Show(
            MainWindow,
            $"发生未处理的错误：{e.Exception.Message}",
            "FrameShelf",
            MessageBoxButton.OK,
            MessageBoxImage.Error);

        e.Handled = true;
    }
}
