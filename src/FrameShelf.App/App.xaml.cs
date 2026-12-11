using System.Windows;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;
using FrameShelf.App.Views;

namespace FrameShelf.App;

public partial class App : Application
{
    private AppServices? _services;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);

        _services = new AppServices();

        MainWindow = new MainWindow
        {
            DataContext = new MainViewModel(_services.FolderScanner)
        };

        MainWindow.Show();
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _services?.Dispose();
        base.OnExit(e);
    }
}
