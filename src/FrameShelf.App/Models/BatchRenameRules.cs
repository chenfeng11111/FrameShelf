using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;

namespace FrameShelf.App.Models;

/// <summary>
/// Naming rule for renaming a group of files with one typed name, following the multi-selection
/// rename of Windows Explorer: with two or more files the first one, in the given order, keeps the
/// typed name and the rest get " (2)", " (3)" … Each file keeps its own extension, the numbers are
/// not zero-padded, and a typed name that already ends in a parenthesised number (for example
/// "Holiday (7)") continues counting from that number. A single file keeps the typed name
/// unchanged, like renaming one file in Explorer.
/// </summary>
/// <remarks>
/// The names are planned in the order the files are renamed. A name that is still held by another
/// file of the batch is skipped, while a name an earlier file just left behind may be reused; that
/// is what the shell does when it renames a selection with one name. It also keeps a batch from
/// renaming one of its files onto the name of a file that has not moved yet: the records have
/// unique paths, so such a duplicate would break the database update halfway through the batch.
/// A file that already carries the typed name keeps it, even when it is not the first file.
/// </remarks>
public static class BatchRenameRules
{
    /// <summary>Digits accepted in a typed trailing number, which keeps the number inside an int.</summary>
    private const int MaxNumberDigits = 9;

    private static readonly Regex TrailingNumber = new(
        @"^(?<stem>.+?)\s+\((?<number>[0-9]{1," + MaxNumberDigits + @"})\)$",
        RegexOptions.CultureInvariant);

    /// <summary>One file of the batch: the folder it is in and its current file name.</summary>
    public readonly record struct Source(string Folder, string FileName);

    /// <summary>The name a source gets; the lists are index-aligned.</summary>
    public readonly record struct Target(string Folder, string FileName);

    /// <summary>
    /// Computes the new names of <paramref name="sources"/> in the given order.
    /// <paramref name="folderEntries"/> holds the names of the entries currently in each folder
    /// (files and directories); a name that is still in use is skipped.
    /// </summary>
    public static IReadOnlyList<Target> BuildTargets(
        IReadOnlyList<Source> sources,
        string baseName,
        IReadOnlyDictionary<string, IReadOnlyCollection<string>> folderEntries)
    {
        ArgumentNullException.ThrowIfNull(sources);
        ArgumentNullException.ThrowIfNull(folderEntries);

        var targets = new List<Target>(sources.Count);

        if (sources.Count == 0)
        {
            return targets;
        }

        var name = (baseName ?? string.Empty).Trim();

        if (sources.Count == 1)
        {
            var only = sources[0];
            targets.Add(new Target(only.Folder, name + Path.GetExtension(only.FileName)));
            return targets;
        }

        // The entries still in the folders change while the batch is planned: a renamed file gives
        // its old name up and takes its new one, so a later file may move into the freed name.
        var occupied = BuildOccupiedNames(folderEntries);
        var planned = new Target?[sources.Count];

        // A typed "Holiday (7)" continues from 7 and has no unnumbered file; anything else gives the
        // typed name to the file that already has it, or to the first file, and counts from 2.
        var stem = name;
        int? number = null;
        var plainOwner = -1;

        if (TryParseTrailingNumber(name, out var typedStem, out var typedNumber))
        {
            stem = typedStem;
            number = typedNumber;
        }
        else
        {
            plainOwner = FindPlainOwner(sources, name);

            if (plainOwner >= 0)
            {
                // A file that already has the typed name keeps it, wherever it is in the list.
                var owner = sources[plainOwner];
                var ownerName = name + Path.GetExtension(owner.FileName);
                Assign(occupied, owner, ownerName);
                planned[plainOwner] = new Target(owner.Folder, ownerName);
                number = 2;
            }
        }

        for (var index = 0; index < sources.Count; index++)
        {
            if (index == plainOwner)
            {
                continue;
            }

            var source = sources[index];
            var extension = Path.GetExtension(source.FileName);
            string candidate;

            if (number is null)
            {
                candidate = name + extension;

                if (!IsTaken(occupied, source, candidate))
                {
                    Assign(occupied, source, candidate);
                    planned[index] = new Target(source.Folder, candidate);
                    number = 2;
                    continue;
                }

                // The typed name belongs to another file, so this one and the rest are numbered.
                number = 2;
            }

            var current = number.Value;
            candidate = NumberedName(stem, current, extension);

            while (IsTaken(occupied, source, candidate))
            {
                if (current == int.MaxValue)
                {
                    throw new InvalidOperationException($"无法为“{stem}”找到可用的编号。");
                }

                current++;
                candidate = NumberedName(stem, current, extension);
            }

            Assign(occupied, source, candidate);
            planned[index] = new Target(source.Folder, candidate);
            number = current == int.MaxValue ? current : current + 1;
        }

        foreach (var target in planned)
        {
            targets.Add(target ?? throw new InvalidOperationException("批量重命名没有为所有文件算出名称。"));
        }

        return targets;
    }

    /// <summary>
    /// Reads a name of the form "Holiday (7)" and returns its stem and number, so that the batch
    /// can continue the sequence from there. Names without such a suffix are not changed.
    /// </summary>
    public static bool TryParseTrailingNumber(string? name, out string stem, out int number)
    {
        var match = TrailingNumber.Match(name ?? string.Empty);

        if (!match.Success
            || !int.TryParse(
                match.Groups["number"].Value,
                NumberStyles.None,
                CultureInfo.InvariantCulture,
                out number))
        {
            stem = (name ?? string.Empty).Trim();
            number = 0;
            return false;
        }

        stem = match.Groups["stem"].Value.TrimEnd();
        return stem.Length > 0;
    }

    /// <summary>The names currently taken in each folder; the selected files are part of them.</summary>
    private static Dictionary<string, HashSet<string>> BuildOccupiedNames(
        IReadOnlyDictionary<string, IReadOnlyCollection<string>> folderEntries)
    {
        var occupied = new Dictionary<string, HashSet<string>>(StringComparer.OrdinalIgnoreCase);

        foreach (var (folder, names) in folderEntries)
        {
            var entries = NamesInFolder(occupied, folder);

            foreach (var name in names)
            {
                if (!string.IsNullOrEmpty(name))
                {
                    entries.Add(name);
                }
            }
        }

        return occupied;
    }

    private static HashSet<string> NamesInFolder(
        Dictionary<string, HashSet<string>> namesByFolder,
        string folder)
    {
        if (!namesByFolder.TryGetValue(folder, out var names))
        {
            names = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            namesByFolder[folder] = names;
        }

        return names;
    }

    /// <summary>
    /// True when another entry currently has <paramref name="candidate"/>. The name of the source
    /// itself counts too, which is what makes the numbered names skip a number that some file of
    /// the batch still holds.
    /// </summary>
    private static bool IsTaken(
        Dictionary<string, HashSet<string>> occupied,
        Source source,
        string candidate) =>
        occupied.TryGetValue(source.Folder, out var names) && names.Contains(candidate);

    /// <summary>Gives the source its new name, so that the names freed by earlier files can be reused.</summary>
    private static void Assign(
        Dictionary<string, HashSet<string>> occupied,
        Source source,
        string candidate)
    {
        var names = NamesInFolder(occupied, source.Folder);
        names.Remove(source.FileName);
        names.Add(candidate);
    }

    /// <summary>
    /// Finds the file that already carries the typed name. It keeps that name instead of being
    /// renamed away while another file takes its place.
    /// </summary>
    private static int FindPlainOwner(IReadOnlyList<Source> sources, string name)
    {
        for (var index = 0; index < sources.Count; index++)
        {
            var source = sources[index];
            var plainName = name + Path.GetExtension(source.FileName);

            if (string.Equals(plainName, source.FileName, StringComparison.OrdinalIgnoreCase))
            {
                return index;
            }
        }

        return -1;
    }

    private static string NumberedName(string stem, int number, string extension) =>
        stem + " (" + number.ToString(CultureInfo.InvariantCulture) + ")" + extension;
}
