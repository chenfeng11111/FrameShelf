using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

public sealed class MediaFormatsTests
{
    [Theory]
    [InlineData("animation.gif", true)]
    [InlineData("ANIMATION.GIF", true)]
    [InlineData("animation.webp", true)]
    [InlineData("animation.png", true)]
    [InlineData("animation.avif", true)]
    [InlineData("photo.jpg", false)]
    [InlineData("photo.heic", false)]
    [InlineData("clip.mp4", false)]
    [InlineData("without-extension", false)]
    public void AnimationSupportFollowsTheExtension(string fileName, bool expected) =>
        Assert.Equal(expected, MediaFormats.SupportsAnimation(fileName));
}