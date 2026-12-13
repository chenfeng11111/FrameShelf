namespace FrameShelf.App.Models;

/// <summary>
/// Rules for the one rating note shared by the whole application. The note is free-form text shown
/// next to the stars; it belongs to neither a media item nor a library.
/// </summary>
public static class RatingNoteRules
{
    /// <summary>Longest rating note kept; longer input is truncated when it is saved.</summary>
    public const int MaxLength = 2000;

    /// <summary>
    /// Trims a rating note and limits its length, so that the value stored in the application
    /// settings always fits the note dialog and the tooltip. An empty result means "no note".
    /// </summary>
    public static string Normalize(string? note)
    {
        var trimmed = (note ?? string.Empty).Trim();

        return trimmed.Length <= MaxLength ? trimmed : trimmed[..MaxLength];
    }
}
