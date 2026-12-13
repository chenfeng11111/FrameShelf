using System.Runtime.InteropServices;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 按照 Windows 资源管理器的方式比较文件夹名：连续的数字按数值比较，因此「2月」排在「10月」
/// 之前；比较不区分大小写。
/// </summary>
internal sealed class NaturalStringComparer : IComparer<string>
{
    /// <summary>共享的比较器；它不保存任何状态。</summary>
    public static NaturalStringComparer Instance { get; } = new();

    private NaturalStringComparer()
    {
    }

    /// <inheritdoc />
    public int Compare(string? x, string? y)
    {
        if (ReferenceEquals(x, y))
        {
            return 0;
        }

        if (x is null)
        {
            return -1;
        }

        if (y is null)
        {
            return 1;
        }

        var result = StrCmpLogicalW(x, y);

        // 系统外壳的比较会忽略大小写；这里再用序数比较作为次要判定，使仅在大小写上不同的名称
        // （例如「travel」和「Travel」）排序保持稳定。
        return result != 0 ? result : string.CompareOrdinal(x, y);
    }

    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int StrCmpLogicalW(string x, string y);
}