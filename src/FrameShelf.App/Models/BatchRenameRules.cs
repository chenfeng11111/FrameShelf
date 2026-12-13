using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;

namespace FrameShelf.App.Models;

/// <summary>
/// 用同一个输入名字为一组文件重命名的命名规则，与 Windows 资源管理器的多选重命名一致：
/// 选中两个及以上文件时，输入的名字作为前缀，每个文件按给定顺序编号为 " (1)"、" (2)" ……，
/// 各自保留原有扩展名。编号不补零；若输入的名字本身已以括号编号结尾（例如 "Holiday (7)"），
/// 则从该编号继续递增。单个文件则保持输入的名字不变，与在资源管理器中重命名单个文件相同。
/// </summary>
/// <remarks>
/// 新名字按文件实际重命名的顺序规划。仍被批内其他文件占用的名字会被跳过，而较早文件
/// 刚刚让出的名字可以复用。这也避免了批内某个文件被改名成另一个尚未移动的文件的名字：
/// 记录中的路径是唯一的，这种重名会在批量处理中途破坏数据库更新。
/// </remarks>
public static class BatchRenameRules
{
    /// <summary>输入名字末尾编号所允许的位数，可保证该编号不会超出 int 范围。</summary>
    private const int MaxNumberDigits = 9;

    private static readonly Regex TrailingNumber = new(
        @"^(?<stem>.+?)\s+\((?<number>[0-9]{1," + MaxNumberDigits + @"})\)$",
        RegexOptions.CultureInvariant);

    /// <summary>批内的一个文件：它所在的文件夹和当前文件名。</summary>
    public readonly record struct Source(string Folder, string FileName);

    /// <summary>某个源文件将获得的名字；两个列表按索引对齐。</summary>
    public readonly record struct Target(string Folder, string FileName);

    /// <summary>
    /// 按给定顺序计算 <paramref name="sources"/> 的新名字。
    /// <paramref name="folderEntries"/> 保存每个文件夹当前条目的名字
    /// （文件和目录）；仍在使用中的名字会被跳过。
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

        // 规划批处理的过程中，文件夹里的条目会不断变化：被重命名的文件放弃旧名字并占用新名字，
        // 因此后面的文件可以移入刚被腾出的名字。
        var occupied = BuildOccupiedNames(folderEntries);

        // 输入的名字若形如 "Holiday (7)"，则从 7 继续编号；其他情况从 1 开始，
        // 以保证批内每个文件都带编号。
        var stem = name;
        var number = 1;

        if (TryParseTrailingNumber(name, out var typedStem, out var typedNumber))
        {
            stem = typedStem;
            number = typedNumber;
        }

        foreach (var source in sources)
        {
            var extension = Path.GetExtension(source.FileName);
            var current = number;
            var candidate = NumberedName(stem, current, extension);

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
            targets.Add(new Target(source.Folder, candidate));
            number = current == int.MaxValue ? current : current + 1;
        }

        return targets;
    }

    /// <summary>
    /// 读取形如 "Holiday (7)" 的名字并返回其主干和编号，以便批处理从该编号继续递增。
    /// 不带此类后缀的名字保持不变。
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

    /// <summary>每个文件夹当前已被占用的名字；选中的文件也包含在内。</summary>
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
    /// 当另一个条目当前占用了 <paramref name="candidate"/> 时返回 true。源文件自身的名字也计入，
    /// 因此带编号的名字会跳过批内某个文件仍占用的编号。
    /// </summary>
    private static bool IsTaken(
        Dictionary<string, HashSet<string>> occupied,
        Source source,
        string candidate) =>
        occupied.TryGetValue(source.Folder, out var names) && names.Contains(candidate);

    /// <summary>给源文件写入新名字，使较早文件腾出的名字可以被复用。</summary>
    private static void Assign(
        Dictionary<string, HashSet<string>> occupied,
        Source source,
        string candidate)
    {
        var names = NamesInFolder(occupied, source.Folder);
        names.Remove(source.FileName);
        names.Add(candidate);
    }

    private static string NumberedName(string stem, int number, string extension) =>
        stem + " (" + number.ToString(CultureInfo.InvariantCulture) + ")" + extension;
}
