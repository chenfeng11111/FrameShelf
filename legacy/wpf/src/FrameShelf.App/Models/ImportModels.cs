namespace FrameShelf.App.Models;

/// <summary>导入文件的处理方式。</summary>
public enum ImportMode
{
    /// <summary>把文件复制到资源库文件夹中。</summary>
    Copy,

    /// <summary>保持文件在原位置，只记录它们的路径。</summary>
    Reference,

    /// <summary>把文件移动到资源库文件夹中；原位置的文件会被移除。</summary>
    Move
}

public sealed class ImportRequest
{
    /// <summary>用户选中的文件和文件夹。</summary>
    public required IReadOnlyList<string> SourcePaths { get; init; }

    public required ImportMode Mode { get; init; }

    /// <summary>
    /// 用于接收复制或移动文件的资源库相对文件夹；为 null 或空表示资源库根目录。
    /// 对 <see cref="ImportMode.Reference"/> 以及已在资源库内的源文件忽略此项。
    /// </summary>
    public string? TargetFolder { get; init; }

    public bool Recursive { get; init; } = true;
}

public sealed class ImportProgress
{
    public int ProcessedFiles { get; init; }

    public int TotalFiles { get; init; }

    public long CopiedBytes { get; init; }

    public long TotalBytes { get; init; }

    public string? CurrentFile { get; init; }
}

public sealed class ImportResult
{
    /// <summary>已登记到资源库中的文件数。</summary>
    public int ImportedCount { get; init; }

    /// <summary>因已在资源库中或已存在完全相同的副本而跳过的文件数。</summary>
    public int SkippedCount { get; init; }

    public int FailedCount { get; init; }

    /// <summary>逐个文件的失败信息，以及关于保持原位的文件的说明。</summary>
    public IReadOnlyList<string> Errors { get; init; } = [];
}
