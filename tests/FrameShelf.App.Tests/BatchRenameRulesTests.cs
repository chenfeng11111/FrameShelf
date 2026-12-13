using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

public sealed class BatchRenameRulesTests
{
    [Fact]
    public void ASingleFileKeepsTheTypedName()
    {
        var targets = Build(
            [Source("照片", "a.jpg")],
            "假期",
            ["a.jpg"]);

        Assert.Equal(["假期.jpg"], Names(targets));
    }

    [Fact]
    public void TheFirstFileTakesTheTypedNameAndTheRestAreNumbered()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg"), Source("照片", "c.jpg")],
            "假期",
            ["a.jpg", "b.jpg", "c.jpg"]);

        Assert.Equal(["假期.jpg", "假期 (2).jpg", "假期 (3).jpg"], Names(targets));
    }

    [Fact]
    public void EveryFileKeepsItsOwnExtension()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.mp4")],
            "假期",
            ["a.jpg", "b.mp4"]);

        Assert.Equal(["假期.jpg", "假期 (2).mp4"], Names(targets));
    }

    [Fact]
    public void TheNumbersAreNotZeroPadded()
    {
        var sources = Enumerable
            .Range(0, 12)
            .Select(index => Source("照片", $"photo{index}.jpg"))
            .ToList();

        var targets = Build(sources, "假期", sources.Select(source => source.FileName).ToArray());

        Assert.Equal("假期 (9).jpg", targets[8].FileName);
        Assert.Equal("假期 (12).jpg", targets[11].FileName);
    }

    [Fact]
    public void ATypedTrailingNumberContinuesTheSequence()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg"), Source("照片", "c.jpg")],
            "假期 (7)",
            ["a.jpg", "b.jpg", "c.jpg"]);

        Assert.Equal(["假期 (7).jpg", "假期 (8).jpg", "假期 (9).jpg"], Names(targets));
    }

    [Fact]
    public void AnExistingFileNameIsSkipped()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg"), Source("照片", "c.jpg")],
            "假期",
            ["假期 (1).jpg", "假期 (3).jpg", "a.jpg", "b.jpg", "c.jpg"]);

        // The typed name itself is free, so it goes to the first file; the numbers then skip the
        // (1) and (3) that are already there.
        Assert.Equal(["假期.jpg", "假期 (2).jpg", "假期 (4).jpg"], Names(targets));
    }

    [Fact]
    public void NumberingStartsAboveAnExistingTypedName()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg")],
            "假期",
            ["假期.jpg", "假期 (2).jpg", "a.jpg", "b.jpg"]);

        Assert.Equal(["假期 (3).jpg", "假期 (4).jpg"], Names(targets));
    }

    [Fact]
    public void ATakenNumberIsSkippedButTheSequenceStaysConsecutive()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg"), Source("照片", "c.jpg")],
            "假期",
            ["假期 (2).jpg", "a.jpg", "b.jpg", "c.jpg"]);

        Assert.Equal(["假期.jpg", "假期 (3).jpg", "假期 (4).jpg"], Names(targets));
    }

    [Fact]
    public void ATypedStartingNumberThatIsTakenMovesOn()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg"), Source("照片", "c.jpg")],
            "假期 (7)",
            ["假期 (7).jpg", "a.jpg", "b.jpg", "c.jpg"]);

        Assert.Equal(["假期 (8).jpg", "假期 (9).jpg", "假期 (10).jpg"], Names(targets));
    }

    [Fact]
    public void AFileNameThatAlreadyHasTheTypedNameKeepsIt()
    {
        var targets = Build(
            [Source("照片", "假期.jpg"), Source("照片", "a.jpg")],
            "假期",
            ["假期.jpg", "a.jpg"]);

        Assert.Equal(["假期.jpg", "假期 (2).jpg"], Names(targets));
    }

    [Fact]
    public void AFileNameThatAlreadyHasTheTypedNameKeepsItEvenWhenItIsNotFirst()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "假期.jpg")],
            "假期",
            ["a.jpg", "假期.jpg"]);

        Assert.Equal(["假期 (2).jpg", "假期.jpg"], Names(targets));
    }

    [Fact]
    public void NumbersStillHeldByAWaitingFileAreSkipped()
    {
        var targets = Build(
            [Source("照片", "假期.jpg"), Source("照片", "假期 (2).jpg")],
            "假期",
            ["假期.jpg", "假期 (2).jpg"]);

        // The shell renames in order: the second file still holds (2) when its turn comes, so it
        // moves on to (3) instead of staying where it is.
        Assert.Equal(["假期.jpg", "假期 (3).jpg"], Names(targets));
    }

    [Fact]
    public void ANamesFreedByAnEarlierFileIsReused()
    {
        var targets = Build(
            [Source("照片", "a (2).jpg"), Source("照片", "b.jpg")],
            "a",
            ["a (2).jpg", "b.jpg"]);

        // The first file takes the typed name; its old name (2) is free when the second file is
        // numbered, so the sequence has no gap.
        Assert.Equal(["a.jpg", "a (2).jpg"], Names(targets));
    }

    [Fact]
    public void ExistingNamesAreComparedWithoutCase()
    {
        var targets = Build(
            [Source("照片", "x.jpg"), Source("照片", "y.jpg")],
            "Holiday",
            ["Holiday (1).JPG", "Holiday.JPG", "x.jpg", "y.jpg"]);

        Assert.Equal(["Holiday (2).jpg", "Holiday (3).jpg"], Names(targets));
    }

    [Fact]
    public void TheNumbersContinueEvenAcrossFolders()
    {
        var targets = Build(
            [Source("A", "x.jpg"), Source("B", "y.jpg")],
            "假期",
            new Dictionary<string, IReadOnlyCollection<string>>(StringComparer.OrdinalIgnoreCase)
            {
                ["A"] = ["假期 (1).jpg", "x.jpg"],
                ["B"] = ["y.jpg"]
            });

        Assert.Equal(["假期.jpg", "假期 (2).jpg"], Names(targets));
        Assert.Equal(["A", "B"], targets.Select(target => target.Folder).ToArray());
    }

    [Fact]
    public void AParenthesisedNameWithoutASpaceIsNotANumber()
    {
        var targets = Build(
            [Source("照片", "a.jpg"), Source("照片", "b.jpg")],
            "假期(7)",
            ["a.jpg", "b.jpg"]);

        Assert.Equal(["假期(7).jpg", "假期(7) (2).jpg"], Names(targets));
    }

    [Fact]
    public void ASingleFileWithATrailingNumberKeepsTheTypedName()
    {
        var targets = Build([Source("照片", "a.jpg")], "假期 (7)", ["a.jpg"]);

        Assert.Equal(["假期 (7).jpg"], Names(targets));
    }

    [Fact]
    public void NoSourcesProduceNoNames()
    {
        var targets = Build([], "假期", []);

        Assert.Empty(targets);
    }

    [Theory]
    [InlineData("假期 (7)", "假期", 7)]
    [InlineData("假期 (0)", "假期", 0)]
    [InlineData("假期  (7)", "假期", 7)]
    [InlineData("假期(7)", null, 0)]
    [InlineData("假期 (7) 副本", null, 0)]
    [InlineData("(7)", null, 0)]
    public void TrailingNumbersAreReadLikeExplorerDoes(string name, string? stem, int number)
    {
        var parsed = BatchRenameRules.TryParseTrailingNumber(name, out var actualStem, out var actualNumber);

        Assert.Equal(stem is not null, parsed);

        if (parsed)
        {
            Assert.Equal(stem, actualStem);
            Assert.Equal(number, actualNumber);
        }
    }

    private static BatchRenameRules.Target[] Build(
        IReadOnlyList<BatchRenameRules.Source> sources,
        string baseName,
        string[] entries,
        string folder = "照片")
    {
        return Build(
            sources,
            baseName,
            new Dictionary<string, IReadOnlyCollection<string>>(StringComparer.OrdinalIgnoreCase)
            {
                [folder] = entries
            });
    }

    private static BatchRenameRules.Target[] Build(
        IReadOnlyList<BatchRenameRules.Source> sources,
        string baseName,
        IReadOnlyDictionary<string, IReadOnlyCollection<string>> folderEntries)
    {
        return BatchRenameRules.BuildTargets(sources, baseName, folderEntries).ToArray();
    }

    private static BatchRenameRules.Source Source(string folder, string fileName) => new(folder, fileName);

    private static string[] Names(IEnumerable<BatchRenameRules.Target> targets) =>
        targets.Select(target => target.FileName).ToArray();
}
