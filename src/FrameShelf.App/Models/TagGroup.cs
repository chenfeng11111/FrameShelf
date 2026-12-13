namespace FrameShelf.App.Models;

/// <summary>
/// 在标签管理器中创建的分组。分组只是整理标签字典，让管理标签或为媒体添加标签时更容易找到；
/// 分组不会影响筛选，也不会影响媒体项的标签。
/// </summary>
public sealed record TagGroup(long Id, string Name);