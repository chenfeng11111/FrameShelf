namespace FrameShelf.App.Models;

/// <summary>
/// 被扫描文件夹中的一个视频，连同存储在 <c>media_metadata</c> 中的时长。
/// </summary>
public sealed class VideoDurationEntry
{
    public required MediaRecord Record { get; init; }

    /// <summary>时长，单位为毫秒；文件没有已存时长时为 0。</summary>
    public long DurationMs { get; init; }

    public int? Width { get; init; }

    public int? Height { get; init; }

    /// <summary>缓存缩略图的指纹，由查重扫描填入。</summary>
    public ulong? VisualHash { get; set; }
}

/// <summary>查重扫描比较哪些内容，以及两个时长需要接近到什么程度。</summary>
public sealed class DuplicateScanOptions
{
    /// <summary>构建「疑似重复」分组时采用的最大差值，单位为毫秒。</summary>
    public const long DefaultToleranceMs = 1000;

    /// <summary>同一分组中最短与最长视频之间允许的差值。</summary>
    public long ToleranceMs { get; init; } = DefaultToleranceMs;

    /// <summary>为 true 时，所选文件夹下各子文件夹中的视频也一并参与。</summary>
    public bool IncludeSubfolders { get; init; }

    /// <summary>
    /// 为 true 时，候选视频的缩略图也会参与比较。关闭后扫描只比较时长，且不会生成缩略图，
    /// 相应行的画面一栏显示「画面未知」。
    /// </summary>
    public bool CompareThumbnails { get; init; } = true;
}

/// <summary>参与比较的一个视频，以及比较时所用的时长。</summary>
public sealed class DuplicateCandidate
{
    public required MediaRecord Record { get; init; }

    public long DurationMs { get; init; }

    public int? Width { get; init; }

    public int? Height { get; init; }

    /// <summary>
    /// 缩略图的指纹；未参与比较时为 null（选项已关闭，或缩略图无法生成）。
    /// 两个指纹相同的候选视频显示的是同一画面。
    /// </summary>
    public ulong? VisualHash { get; set; }

    /// <summary>
    /// 处理分组时规则建议保留的条目为 true。该值在构建分组时赋值，
    /// 因此始终对应该候选视频最终所属的分组。
    /// </summary>
    public bool IsSuggestedKeep { get; set; }
}

/// <summary>同一分组内各成员在画面上的关系。</summary>
public enum DuplicateGroupVisualKind
{
    /// <summary>未比较画面；该分组只按相近的时长聚合。</summary>
    NotCompared,

    /// <summary>所有成员显示同一画面，即同一段素材的副本。</summary>
    SamePicture,

    /// <summary>
    /// 画面与其时长分组中其他所有成员都不同的视频（或画面未知的视频）。它被单独列出，
    /// 以免结果中漏掉任何内容。
    /// </summary>
    SinglePicture,

    /// <summary>
    /// 用户手动合并的分组，通常是因为这些视频互为副本但封面不同。
    /// 容差变化时以及窗口打开期间，该分组保持不变。
    /// </summary>
    Manual
}

/// <summary>时长足够接近、可视为彼此可能副本的视频。</summary>
/// <remarks>
/// <see cref="Items"/> 按时长排序，因此 <see cref="AnchorMs"/> 是最短成员，分组围绕它构建：
/// 其余每个成员都在该基准的容差范围内，这也使得 <see cref="MaxDeltaMs"/> 不会大于容差。
/// </remarks>
public sealed class DuplicateGroup
{
    public required IReadOnlyList<DuplicateCandidate> Items { get; init; }

    /// <summary>各成员是否共用同一画面；在比较完缩略图后确定。</summary>
    public DuplicateGroupVisualKind VisualKind { get; init; } = DuplicateGroupVisualKind.NotCompared;

    /// <summary>最短成员的时长，单位为毫秒。</summary>
    public long AnchorMs => Items.Count == 0 ? 0 : Items[0].DurationMs;

    /// <summary>最长成员与最短成员的时长差，单位为毫秒。</summary>
    public long MaxDeltaMs => Items.Count == 0 ? 0 : Items[^1].DurationMs - Items[0].DurationMs;
}

/// <summary>一次查重扫描的结果：找到的分组以及不得不跳过的内容。</summary>
public sealed class DuplicateScanResult
{
    public required IReadOnlyList<DuplicateGroup> Groups { get; init; }

    /// <summary>
    /// 参与比较的视频，以及比较时所用的时长。保留这些数据，使弹窗在容差变化时
    /// 可以重新分组，而无需再次读取资源库。
    /// </summary>
    public IReadOnlyList<DuplicateCandidate> Candidates { get; init; } = [];

    /// <summary>扫描范围内的视频总数，无论其时长如何。</summary>
    public int VideoCount { get; init; }

    /// <summary>时长可用、因而可以参与比较的视频数。</summary>
    public int ComparedCount { get; init; }

    /// <summary>时长无法读取的视频数（MediaInfo 没有返回可用结果）。</summary>
    public int UnreadableCount { get; init; }

    /// <summary>文件已不存在、因而无可比较内容的视频数。</summary>
    public int MissingCount { get; init; }

    /// <summary>已计算缩略图指纹、因而画面可参与比较的候选视频数。</summary>
    public int FingerprintedCount { get; init; }

    /// <summary>没有可用缩略图的候选视频数；它们的画面保持未知。</summary>
    public int FingerprintMissingCount { get; init; }

    /// <summary>是否比较过缩略图；该选项被关闭时为 false。</summary>
    public bool ComparedThumbnails { get; init; }

    public long ToleranceMs { get; init; }

    public bool IncludeSubfolders { get; init; }
}

/// <summary>扫描当前进行到哪个阶段。</summary>
public enum DuplicateScanStage
{
    /// <summary>正在逐个读取从未分析过的视频时长。</summary>
    MeasuringDurations,

    /// <summary>正在计算候选视频缩略图的指纹，以便比较画面。</summary>
    ComparingThumbnails,

    /// <summary>时长已全部获取，正在构建分组。</summary>
    Grouping
}

/// <summary>查重扫描的进度。</summary>
/// <param name="Stage">这些数字所属的扫描阶段。</param>
/// <param name="Completed">已测量的视频数（包括没有得出任何结果的视频）。</param>
/// <param name="Total">测量开始时需要测量的视频总数。</param>
public readonly record struct DuplicateScanProgress(DuplicateScanStage Stage, int Completed, int Total);
