namespace FrameShelf.App.Models;

/// <summary>
/// 在标签管理器中创建的标签，附带带有该标签的媒体项数量，以及它列在哪个分组下
/// （未分组时为 <see langword="null"/>）。
/// </summary>
public sealed record Tag(long Id, string Name, int MediaCount, long? GroupId = null);