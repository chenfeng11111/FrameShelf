using System.Runtime.InteropServices;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Compares folder names the way Windows Explorer does: digit runs are compared by their numeric
/// value, so "2月" is listed before "10月", and the comparison is case-insensitive.
/// </summary>
internal sealed class NaturalStringComparer : IComparer<string>
{
    /// <summary>The shared comparer; it keeps no state.</summary>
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

        // The shell comparison ignores case; the ordinal tie-break keeps the order stable for names
        // that only differ in case (for example "travel" and "Travel").
        return result != 0 ? result : string.CompareOrdinal(x, y);
    }

    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int StrCmpLogicalW(string x, string y);
}