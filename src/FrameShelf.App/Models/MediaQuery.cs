namespace FrameShelf.App.Models;

public enum MediaSortField
{
    FileName,
    Size,

    /// <summary>视频时长；非视频文件以及没有元数据的视频按零计算。</summary>
    Duration,

    LastWriteTime,
    Rating,
    ImportedAt,

    /// <summary>
    /// 打乱后的顺序。<see cref="MediaQuery.RandomSeed"/> 决定排列结果，因此只有新种子要求
    /// 重新打乱时列表才会变动。
    /// </summary>
    Random
}

public enum SortDirection
{
    Ascending,
    Descending
}

/// <summary>选择多个标签的筛选器如何组合这些标签。</summary>
public enum TagMatchMode
{
    /// <summary>媒体必须带有全部选中的标签。</summary>
    All,

    /// <summary>媒体必须带有至少一个选中的标签。</summary>
    Any
}

/// <summary>
/// 浏览资源库媒体时的筛选与排序选项。所有已设置的选项按 AND 组合。
/// </summary>
public sealed class MediaQuery
{
    /// <summary>把结果限制为资源库内文件或外部引用文件；null 表示两者都包含。</summary>
    public MediaLocationKind? LocationKind { get; init; }

    /// <summary>
    /// 要显示的确切文件夹。必须与 <see cref="LocationKind"/> 一起使用：资源库内文件的路径
    /// 相对于资源库根目录，外部引用文件的路径为绝对路径。
    /// </summary>
    public string? Folder { get; init; }

    /// <summary>
    /// 为 true 时包含 <see cref="Folder"/> 子文件夹中的媒体。为 false 时只精确匹配
    /// <see cref="Folder"/>，文件夹树正是这样筛选其选中项的。
    /// </summary>
    public bool IncludeSubfolders { get; init; }

    /// <summary>为 true 时只返回评分为 0 的媒体。</summary>
    public bool UnratedOnly { get; init; }

    /// <summary>设置后只返回评分大于或等于该值的媒体。</summary>
    public int? MinRating { get; init; }

    /// <summary>用于筛选的标签；为空表示不按标签筛选。</summary>
    public IReadOnlyList<long> TagIds { get; init; } = [];

    public TagMatchMode TagMatch { get; init; } = TagMatchMode.All;

    /// <summary>与文件名匹配的子串，不区分大小写。</summary>
    public string? SearchText { get; init; }

    public MediaSortField SortField { get; init; } = MediaSortField.FileName;

    public SortDirection SortDirection { get; init; } = SortDirection.Ascending;

    /// <summary>
    /// <see cref="MediaSortField.Random"/> 随机顺序的种子。相同的种子总是产生相同的顺序，
    /// 因此不算重新打乱的刷新——重命名、修改标签、在搜索框中按键——不会让卡片换位置。
    /// 更改种子即要求换一种打乱结果。
    /// </summary>
    public int RandomSeed { get; init; }
}
