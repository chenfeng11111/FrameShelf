using System.Windows;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 把窗口提到最前。在拖放等由其他窗口发起的操作之后，Windows 的前台锁定可能让普通的
/// <see cref="Window.Activate"/> 无法真正把窗口抬到最上层，因此先切换一次 Topmost 再还原，
/// 最后再激活窗口，使它及其弹窗都显示在最前面。
/// </summary>
public static class WindowActivation
{
    public static void BringToFront(Window? window)
    {
        if (window is null)
        {
            return;
        }

        if (!window.IsVisible)
        {
            window.Show();
        }

        if (window.WindowState == WindowState.Minimized)
        {
            window.WindowState = WindowState.Normal;
        }

        window.Topmost = true;
        window.Topmost = false;
        window.Activate();
        window.Focus();
    }
}
