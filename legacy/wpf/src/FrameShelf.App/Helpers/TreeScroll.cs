using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 把树滚动到它的某一项。应用中的两棵文件夹树都会以编程方式选中一个文件夹——
/// 媒体项所属的文件夹、文件被移动到的文件夹——而刚刚填充或展开的树不会自行滚动到
/// 该选中项。
/// </summary>
internal static class TreeScroll
{
    /// <summary>
    /// 将 <paramref name="item"/> 带入视野，并在它未被完全显示时将其居中。树已经完整显示的项
    /// 会留在原处，因此重复发出请求不会让树在指针下方移动。
    /// </summary>
    public static void Center(ItemsControl parent, object? item)
    {
        ArgumentNullException.ThrowIfNull(parent);

        if (item is null
            || FindContainer(parent, item) is not { } container
            || FindDescendant<ScrollViewer>(parent) is not { } scrollViewer)
        {
            return;
        }

        var top = container.TranslatePoint(new Point(0, 0), scrollViewer).Y;

        if (top >= 0 && top + container.ActualHeight <= scrollViewer.ViewportHeight)
        {
            return;
        }

        var contentTop = top + scrollViewer.VerticalOffset;
        var centered = contentTop - ((scrollViewer.ViewportHeight - container.ActualHeight) / 2);

        scrollViewer.ScrollToVerticalOffset(Math.Max(0, centered));
    }

    /// <summary>在 <paramref name="parent"/> 之下查找 <paramref name="item"/> 的容器。</summary>
    private static TreeViewItem? FindContainer(ItemsControl parent, object item)
    {
        if (parent.ItemContainerGenerator.ContainerFromItem(item) is TreeViewItem match)
        {
            return match;
        }

        foreach (var child in parent.Items)
        {
            if (parent.ItemContainerGenerator.ContainerFromItem(child) is not TreeViewItem container)
            {
                continue;
            }

            if (FindContainer(container, item) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }

    /// <summary>在可视化树中查找 <typeparamref name="T"/> 的第一个后代。</summary>
    private static T? FindDescendant<T>(DependencyObject parent)
        where T : DependencyObject
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);

            if (child is T match)
            {
                return match;
            }

            if (FindDescendant<T>(child) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }
}
