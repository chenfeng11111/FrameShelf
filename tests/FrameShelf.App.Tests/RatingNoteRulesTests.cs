using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

public sealed class RatingNoteRulesTests
{
    [Fact]
    public void NormalizeTrimsOuterWhitespace()
    {
        Assert.Equal("用来记录值得收藏的片子", RatingNoteRules.Normalize("  用来记录值得收藏的片子 \r\n"));
    }

    [Fact]
    public void NormalizeKeepsInnerLineBreaks()
    {
        Assert.Equal("第一行\n第二行", RatingNoteRules.Normalize(" 第一行\n第二行 "));
    }

    [Fact]
    public void NormalizeTruncatesLongNotes()
    {
        var note = new string('评', RatingNoteRules.MaxLength + 25);

        var normalized = RatingNoteRules.Normalize(note);

        Assert.Equal(RatingNoteRules.MaxLength, normalized.Length);
    }

    [Fact]
    public void MissingNoteNormalizesToEmpty()
    {
        Assert.Empty(RatingNoteRules.Normalize(null));
        Assert.Empty(RatingNoteRules.Normalize("   "));
    }
}
