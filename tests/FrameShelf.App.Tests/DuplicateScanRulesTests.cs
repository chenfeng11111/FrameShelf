using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class DuplicateScanRulesTests
{
    [Fact]
    public void GroupsLengthsWithinTheTolerance()
    {
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("a.mp4", 600_000),
            Candidate("b.mp4", 600_400),
            Candidate("c.mp4", 601_200),
            Candidate("d.mp4", 700_000)
        ],
        1_000);

        // c (1.2 s away from the anchor) belongs to no group of its own, and d is alone as well.
        var group = Assert.Single(groups);
        Assert.Equal(["a.mp4", "b.mp4"], group.Items.Select(item => item.Record.FileName));
        Assert.Equal(400, group.MaxDeltaMs);
    }

    [Fact]
    public void DoesNotChainNeighboursIntoOneGroup()
    {
        // Each neighbour is 0.9 s away from the previous one, but the last is 1.8 s from the anchor.
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("a.mp4", 10_000),
            Candidate("b.mp4", 10_900),
            Candidate("c.mp4", 11_800)
        ],
        1_000);

        var group = Assert.Single(groups);
        Assert.Equal(["a.mp4", "b.mp4"], group.Items.Select(item => item.Record.FileName));
        Assert.True(group.MaxDeltaMs <= 1_000);
    }

    [Fact]
    public void DifferenceExactlyAtTheToleranceBelongsToTheGroup()
    {
        var group = Assert.Single(DuplicateScanRules.GroupByDuration(
            [Candidate("a.mp4", 10_000), Candidate("b.mp4", 11_000)],
            1_000));

        Assert.Equal(1_000, group.MaxDeltaMs);
        Assert.Equal(2, group.Items.Count);
    }

    [Fact]
    public void ZeroToleranceOnlyGroupsIdenticalLengths()
    {
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("a.mp4", 10_000),
            Candidate("b.mp4", 10_000),
            Candidate("c.mp4", 10_001),
            Candidate("d.mp4", 10_001)
        ],
        0);

        Assert.Equal(2, groups.Count);
        Assert.All(groups, group => Assert.Equal(0, group.MaxDeltaMs));
        Assert.Equal(["a.mp4", "b.mp4"], groups[0].Items.Select(item => item.Record.FileName));
        Assert.Equal(["c.mp4", "d.mp4"], groups[1].Items.Select(item => item.Record.FileName));
    }

    [Fact]
    public void VideosWithoutDurationAndLoneVideosAreLeftOut()
    {
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("unknown.mp4", 0),
            Candidate("alone.mp4", 50_000),
            Candidate("a.mp4", 10_000),
            Candidate("b.mp4", 10_100)
        ],
        1_000);

        var group = Assert.Single(groups);
        Assert.Equal(["a.mp4", "b.mp4"], group.Items.Select(item => item.Record.FileName));
    }

    [Fact]
    public void GroupsAreOrderedByLengthAndMembersOfAGroupToo()
    {
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("late-b.mp4", 90_000),
            Candidate("early-b.mp4", 10_100),
            Candidate("late-a.mp4", 90_200),
            Candidate("early-a.mp4", 10_000)
        ],
        1_000);

        Assert.Equal(2, groups.Count);
        Assert.Equal(10_000, groups[0].AnchorMs);
        Assert.Equal(90_000, groups[1].AnchorMs);
        Assert.Equal(["early-a.mp4", "early-b.mp4"], groups[0].Items.Select(item => item.Record.FileName));
        Assert.Equal(["late-b.mp4", "late-a.mp4"], groups[1].Items.Select(item => item.Record.FileName));
    }

    [Fact]
    public void TheLargestFileIsSuggestedToKeep()
    {
        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("small.mp4", 10_000, size: 100),
            Candidate("large.mp4", 10_100, size: 900),
            Candidate("middle.mp4", 10_200, size: 500)
        ],
        1_000);

        var group = Assert.Single(groups);
        var keep = Assert.Single(group.Items, item => item.IsSuggestedKeep);
        Assert.Equal("large.mp4", keep.Record.FileName);
    }

    [Fact]
    public void EqualSizesPreferTheLibraryCopyAndThenTheOldestImport()
    {
        var importedLater = Video(
            id: 2,
            fileName: "lib-later.mp4",
            size: 500,
            importedAt: new DateTimeOffset(2024, 5, 1, 0, 0, 0, TimeSpan.Zero));
        var importedEarlier = Video(
            id: 3,
            fileName: "lib-earlier.mp4",
            size: 500,
            importedAt: new DateTimeOffset(2024, 2, 1, 0, 0, 0, TimeSpan.Zero));
        var referenced = new MediaRecord
        {
            Id = 4,
            LocationKind = MediaLocationKind.Referenced,
            StoredPath = "D:\\elsewhere\\ref.mp4",
            Folder = "D:\\elsewhere",
            FileName = "ref.mp4",
            Kind = MediaKind.Video,
            SizeBytes = 500,
            LastWriteTime = new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
            ImportedAt = new DateTimeOffset(2023, 1, 1, 0, 0, 0, TimeSpan.Zero)
        };

        var groups = DuplicateScanRules.GroupByDuration(
        [
            Candidate("lib-later.mp4", 10_000, record: importedLater),
            Candidate("lib-earlier.mp4", 10_100, record: importedEarlier),
            Candidate("ref.mp4", 10_200, record: referenced)
        ],
        1_000);

        var keep = Assert.Single(Assert.Single(groups).Items, item => item.IsSuggestedKeep);
        Assert.Equal(3, keep.Record.Id);
        Assert.Equal(MediaLocationKind.Library, keep.Record.LocationKind);
    }

    [Fact]
    public void RegroupingResetsTheSuggestedKeepOfThePreviousRun()
    {
        var entries = new List<VideoDurationEntry>
        {
            Entry("a.mp4", 10_000, size: 100),
            Entry("b.mp4", 10_500, size: 900)
        };

        var strict = DuplicateScanRules.Regroup(entries, 0, comparePictures: false, out _);
        Assert.Empty(strict);

        var loose = DuplicateScanRules.Regroup(entries, 1_000, comparePictures: false, out var candidates);
        Assert.Equal(2, candidates.Count);
        var group = Assert.Single(loose);
        Assert.Equal("b.mp4", Assert.Single(group.Items, item => item.IsSuggestedKeep).Record.FileName);
    }

    [Fact]
    public void ResolveToleranceFallsBackToTheClosestOptionBelow()
    {
        Assert.Equal(1_000, DuplicateScanRules.ResolveTolerance(1_000).ToleranceMs);
        Assert.Equal(1_000, DuplicateScanRules.ResolveTolerance(2_000).ToleranceMs);
        Assert.Equal(0, DuplicateScanRules.ResolveTolerance(-5).ToleranceMs);
        Assert.Equal(10_000, DuplicateScanRules.ResolveTolerance(60_000).ToleranceMs);
    }

    [Fact]
    public void DefaultToleranceIsOneSecond()
    {
        Assert.Equal(DuplicateScanOptions.DefaultToleranceMs, DuplicateScanRules.DefaultTolerance.ToleranceMs);
    }

    [Fact]
    public void OnlyLengthsThatCouldPairWithinTheLargestToleranceNeedAPicture()
    {
        var entries = new List<VideoDurationEntry>
        {
            Entry("a.mp4", 10_000),
            Entry("b.mp4", 10_500),
            Entry("lonely.mp4", 30_000),
            Entry("c.mp4", 60_000),
            Entry("d.mp4", 60_200)
        };

        var needed = DuplicateScanRules.PicturesThatCouldBeCompared(entries, DuplicateScanRules.MaxToleranceMs);

        Assert.Equal(["a.mp4", "b.mp4", "c.mp4", "d.mp4"], needed.Select(entry => entry.Record.FileName));

        // A narrower window covers only the pair that is 0.2 s apart.
        var narrow = DuplicateScanRules.PicturesThatCouldBeCompared(entries, 250);
        Assert.Equal(["c.mp4", "d.mp4"], narrow.Select(entry => entry.Record.FileName));
    }

    [Fact]
    public void ALongGroupIsSplitIntoGroupsOfMatchingPictures()
    {
        // Four videos of about the same length, but two pairs: two different clips, each duplicated.
        var groups = DuplicateScanRules.Group(
        [
            Candidate("a1.mp4", 10_000, hash: 0UL),
            Candidate("a2.mp4", 10_100, hash: 0UL),
            Candidate("b1.mp4", 10_200, hash: ulong.MaxValue),
            Candidate("b2.mp4", 10_300, hash: ulong.MaxValue)
        ],
        1_000,
        comparePictures: true);

        Assert.Equal(2, groups.Count);
        Assert.All(groups, group => Assert.Equal(DuplicateGroupVisualKind.SamePicture, group.VisualKind));
        Assert.Equal(["a1.mp4", "a2.mp4"], groups[0].Items.Select(item => item.Record.FileName));
        Assert.Equal(["b1.mp4", "b2.mp4"], groups[1].Items.Select(item => item.Record.FileName));
        Assert.All(groups, group => Assert.Single(group.Items, item => item.IsSuggestedKeep));
        Assert.All(groups, group => Assert.InRange(group.MaxDeltaMs, 0, 1_000));
    }

    [Fact]
    public void APictureThatMatchesNothingGetsItsOwnGroupAndIsNotSuggested()
    {
        var groups = DuplicateScanRules.Group(
        [
            Candidate("a1.mp4", 10_000, hash: 0UL),
            Candidate("a2.mp4", 10_100, hash: 0UL),
            Candidate("odd.mp4", 10_200, hash: ulong.MaxValue),
            Candidate("unknown.mp4", 10_300)
        ],
        1_000,
        comparePictures: true);

        Assert.Equal(3, groups.Count);

        Assert.Equal(DuplicateGroupVisualKind.SamePicture, groups[0].VisualKind);
        Assert.Equal(2, groups[0].Items.Count);

        Assert.Equal(DuplicateGroupVisualKind.SinglePicture, groups[1].VisualKind);
        Assert.Equal("odd.mp4", Assert.Single(groups[1].Items).Record.FileName);
        Assert.False(groups[1].Items[0].IsSuggestedKeep);

        Assert.Equal(DuplicateGroupVisualKind.SinglePicture, groups[2].VisualKind);
        Assert.Equal("unknown.mp4", Assert.Single(groups[2].Items).Record.FileName);
        Assert.False(groups[2].Items[0].IsSuggestedKeep);
    }

    [Fact]
    public void WithoutAnyPictureTheLengthGroupIsKeptTogether()
    {
        var groups = DuplicateScanRules.Group(
        [
            Candidate("a.mp4", 10_000),
            Candidate("b.mp4", 10_100),
            Candidate("c.mp4", 10_200)
        ],
        1_000,
        comparePictures: true);

        var group = Assert.Single(groups);
        Assert.Equal(DuplicateGroupVisualKind.NotCompared, group.VisualKind);
        Assert.Equal(3, group.Items.Count);
    }

    [Fact]
    public void TurningThePictureComparisonOffKeepsOneLengthGroup()
    {
        var groups = DuplicateScanRules.Group(
        [
            Candidate("a.mp4", 10_000, hash: 0UL),
            Candidate("b.mp4", 10_100, hash: ulong.MaxValue)
        ],
        1_000,
        comparePictures: false);

        var group = Assert.Single(groups);
        Assert.Equal(DuplicateGroupVisualKind.NotCompared, group.VisualKind);
        Assert.Equal(2, group.Items.Count);
    }

    private static DuplicateCandidate Candidate(
        string fileName,
        long durationMs,
        long size = 100,
        MediaRecord? record = null,
        ulong? hash = null) => new()
    {
        Record = record ?? TestRecords.Library(fileName, fileName, sizeBytes: size, kind: MediaKind.Video),
        DurationMs = durationMs,
        VisualHash = hash
    };

    private static VideoDurationEntry Entry(string fileName, long durationMs, long size = 100) => new()
    {
        Record = TestRecords.Library(fileName, fileName, sizeBytes: size, kind: MediaKind.Video),
        DurationMs = durationMs
    };

    private static MediaRecord Video(
        long id,
        string fileName,
        long size,
        DateTimeOffset importedAt) => new()
    {
        Id = id,
        LocationKind = MediaLocationKind.Library,
        StoredPath = fileName,
        Folder = string.Empty,
        FileName = fileName,
        Kind = MediaKind.Video,
        SizeBytes = size,
        LastWriteTime = new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
        ImportedAt = importedAt
    };
}
