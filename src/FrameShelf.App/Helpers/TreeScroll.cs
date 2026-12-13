using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Scrolls a tree to one of its items. Both folder trees of the app select a folder programmatically —
/// the folder of a media item, the folder a file is moved to — and a tree that was just filled or
/// expanded does not scroll to that selection on its own.
/// </summary>
internal static class TreeScroll
{
    /// <summary>
    /// Brings <paramref name="item"/> into view and centers it when it was not fully visible. An item
    /// the tree already shows completely is left where it is, so repeating the request does not move
    /// the tree under the pointer.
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

    /// <summary>Finds the container of <paramref name="item"/> below <paramref name="parent"/>.</summary>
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

    /// <summary>Finds the first descendant of <typeparamref name="T"/> in the visual tree.</summary>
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
