using DynamicIsland.Core.Island;
using DynamicIsland.Core.LiveTranslate;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;

namespace DynamicIsland.Core.Tests;

public sealed class TranslationAndPerformanceTests
{
    [Fact]
    public void SplitByUtf8Budget_PrefersSentenceOrSpaceBoundaries()
    {
        string text = "Hello world from dynamic island. This is a second sentence. And a third one here.";
        var parts = TranslationClient.SplitByUtf8Budget(text, 40);

        Assert.True(parts.Count >= 2);
        Assert.All(parts, part => Assert.True(System.Text.Encoding.UTF8.GetByteCount(part) <= 40));
        // 优先在句末标点或空格处断开，不应把 "sentence" 切成半个单词
        Assert.DoesNotContain(parts, p => p.EndsWith("sent", StringComparison.Ordinal));
    }

    [Fact]
    public void LiveTranslationPump_UsesFasterIntervalForNonDefaultProviders()
    {
        Assert.Equal(TimeSpan.FromMilliseconds(800), LiveTranslationPump.AdaptiveIntervalFor(TranslateApiKind.Default));
        Assert.Equal(TimeSpan.FromMilliseconds(220), LiveTranslationPump.AdaptiveIntervalFor(TranslateApiKind.Custom));
        Assert.Equal(TimeSpan.FromMilliseconds(220), LiveTranslationPump.AdaptiveIntervalFor(TranslateApiKind.DeepL));
        Assert.Equal(TimeSpan.FromMilliseconds(220), LiveTranslationPump.AdaptiveIntervalFor(TranslateApiKind.Azure));
        Assert.Equal(TimeSpan.FromMilliseconds(220), LiveTranslationPump.AdaptiveIntervalFor(TranslateApiKind.Libre));
    }

    [Fact]
    public void AppearancePolicy_ClampsAndSnapsLiveTranslateSizeAndPerformance()
    {
        var settings = new AppSettings
        {
            LiveTranslateWidth = 1200,
            LiveTranslateHeight = 100,
            PerformanceMode = "PowerSave"
        };
        AppearancePolicy.Sanitize(settings);

        Assert.Equal(AppearancePolicy.MaxLiveTranslateWidth, settings.LiveTranslateWidth);
        Assert.Equal(AppearancePolicy.MinLiveTranslateHeight, settings.LiveTranslateHeight);
        Assert.Equal(AppearancePolicy.PowerSavePerformanceSetting, settings.PerformanceMode);

        Assert.Equal(650, AppearancePolicy.ClampLiveTranslateWidth(654));
        Assert.Equal(320, AppearancePolicy.ClampLiveTranslateHeight(316));

        Assert.Equal(IslandSkin.Acrylic, AppearancePolicy.ParseSkin("acrylic"));
        Assert.Equal("acrylic", AppearancePolicy.ToSetting(IslandSkin.Acrylic));
        Assert.True(AppearancePolicy.IsTranslucent(IslandSkin.Acrylic));
        Assert.True(AppearancePolicy.IsTranslucent(IslandSkin.Glass));
        Assert.False(AppearancePolicy.IsTranslucent(IslandSkin.Default));
    }

    [Fact]
    public void IslandMetrics_ExpandsHostWhenCustomLiveTranslateSizeIsLarge()
    {
        var host = IslandMetrics.HostDip(IslandOrientation.Horizontal, 1.0, 900, 520);
        Assert.True(host.Width >= 900 + 160);
        Assert.True(host.Height >= 520 + 100);

        var frame = IslandMetrics.FrameFor(IslandMode.LiveTranslate, true, IslandOrientation.Horizontal, 1.0, 880, 480);
        Assert.Equal(880, frame.Width);
        Assert.Equal(480, frame.Height);
    }

    [Fact]
    public void GlassWork_LowPowerBudgetAdaptsForIntegratedGpu()
    {
        Assert.True(GlassWork.IsLowPowerBudget(PerformanceProfile.Auto, integratedGpu: true));
        Assert.False(GlassWork.IsLowPowerBudget(PerformanceProfile.Auto, integratedGpu: false));
        Assert.True(GlassWork.IsLowPowerBudget(PerformanceProfile.PowerSave, integratedGpu: false));
        Assert.False(GlassWork.IsLowPowerBudget(PerformanceProfile.Quality, integratedGpu: true));

        Assert.Equal(512, GlassWork.GpuOutputCap(lowPower: true));
        Assert.Equal(1024, GlassWork.GpuOutputCap(lowPower: false));
        Assert.False(GlassWork.ShouldCapture(moving: false, resizing: false, secondsSinceCapture: 0.04, captureInFlight: false, frosted: false, lowPower: true));
        Assert.True(GlassWork.ShouldCapture(moving: false, resizing: false, secondsSinceCapture: 0.07, captureInFlight: false, frosted: false, lowPower: true));
    }
}
