using DynamicIsland.Core.Clipboard;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Media;
using DynamicIsland.Core.Shelf;
using DynamicIsland.Core.SystemState;

namespace DynamicIsland.Core.Tests;

public sealed class ExpressiveFeaturesTests
{
    [Fact]
    public void ShelfStore_DeduplicatesLimitsAndFormatsSizes()
    {
        var store = new ShelfStore();
        var now = DateTime.UtcNow;
        store.AddRange([
            new ShelfItem(@"C:\a.png", "a.png", 1536, false, now),
            new ShelfItem(@"C:\b.pdf", "b.pdf", 2 * 1024 * 1024, false, now)
        ]);
        Assert.Equal(2, store.Count);
        Assert.Equal("b.pdf", store.Items[0].Name);

        // 重复添加大小写不同的路径会去重并置顶
        store.AddRange([new ShelfItem(@"c:\a.png", "a.png", 1536, false, now.AddSeconds(1))]);
        Assert.Equal(2, store.Count);
        Assert.Equal("a.png", store.Items[0].Name);

        Assert.True(store.Remove(@"C:\A.PNG"));
        Assert.Equal(1, store.Count);
        Assert.Equal("文件夹", ShelfStore.FormatSize(0, isDirectory: true));
        Assert.Equal("1.5 KB", ShelfStore.FormatSize(1536, isDirectory: false));
        Assert.Equal("2.5 MB", ShelfStore.FormatSize((long)(2.5 * 1024 * 1024), isDirectory: false));
        Assert.Equal("1.25 GB", ShelfStore.FormatSize((long)(1.25 * 1024 * 1024 * 1024), isDirectory: false));
    }

    [Fact]
    public void ClipboardHistoryStore_DeduplicatesSuppressesEchoAndCapsCount()
    {
        var history = new ClipboardHistoryStore();
        var t0 = DateTime.UtcNow;
        Assert.True(history.Record("hello\r\n   world", t0));
        Assert.Equal("hello world", history.Entries[0].Preview);

        history.SuppressNext("hello\r\n   world");
        Assert.False(history.Record("hello\r\n   world", t0.AddSeconds(1)));

        for (int i = 0; i < 30; i++)
            history.Record($"entry-{i}", t0.AddSeconds(i + 2));
        Assert.Equal(ClipboardHistoryStore.MaxEntries, history.Count);
        Assert.Equal("entry-29", history.Entries[0].Text);
    }

    [Fact]
    public void SystemStatsFormat_FormatsHumanReadableRatesAndBars()
    {
        Assert.Equal("0K", SystemStatsFormat.FormatRate(100));
        Assert.Equal("10.0K", SystemStatsFormat.FormatRate(10240));
        Assert.Equal("2.5M", SystemStatsFormat.FormatRate(2.5 * 1024 * 1024));

        var snap = new SystemSnapshot(24, 58, 9.2, 16.0, 1.5 * 1024 * 1024, 64 * 1024);
        Assert.Contains("CPU 24%", SystemStatsFormat.CompactCapsule(snap));
        Assert.Contains("内存 58%", SystemStatsFormat.DetailedBar(snap));
    }

    [Fact]
    public void AccentColorMath_ExtractsVividDominantHueIgnoringNeutralPixels()
    {
        // 16x16 BGRA buffer: left half pure black, right half vivid teal/blue (R=20, G=180, B=240)
        int w = 16, h = 16, stride = w * 4;
        var buf = new byte[stride * h];
        for (int y = 0; y < h; y++)
        for (int x = 0; x < w; x++)
        {
            int idx = y * stride + x * 4;
            if (x >= 8)
            {
                buf[idx] = 240;     // B
                buf[idx + 1] = 180; // G
                buf[idx + 2] = 20;  // R
                buf[idx + 3] = 255; // A
            }
            else
            {
                buf[idx + 3] = 255; // opaque black
            }
        }

        var accent = AccentColorMath.ExtractDominant(buf, w, h, stride);
        Assert.True(accent.B > accent.R + 40);
        Assert.True(accent.G > accent.R + 20);
    }

    [Fact]
    public void GlowPolicy_PrioritizesFileDropOverLiveTranslateAndTimer()
    {
        Assert.Equal(EdgeGlowKind.FileDrop, GlowPolicy.Choose(true, true, true, true, true, true));
        Assert.Equal(EdgeGlowKind.LiveTranslate, GlowPolicy.Choose(false, true, true, true, true, true));
        Assert.Equal(EdgeGlowKind.Charging, GlowPolicy.Choose(false, false, true, true, true, true));
        Assert.Equal(EdgeGlowKind.FocusTimer, GlowPolicy.Choose(false, false, false, false, true, true));

        var sample = GlowPolicy.Sample(EdgeGlowKind.LiveTranslate, 0.5, AccentColorMath.DefaultAccent);
        Assert.InRange(sample.Opacity, 0.2, 0.8);
    }

    [Fact]
    public void IslandDirector_HandlesShelfAndClipboardModesAndIdleCapsuleWidths()
    {
        var director = new IslandDirector();
        var now = DateTime.UtcNow;

        director.SetFileDragHover(true, now);
        Assert.Equal(IslandMode.Shelf, director.Mode);
        Assert.True(director.Expanded);
        Assert.True(director.ShelfOpen);

        director.SetShelf(false);
        Assert.Equal(IslandMode.Idle, director.Mode);

        director.SetClipboardHistory(true);
        Assert.Equal(IslandMode.ClipboardHistory, director.Mode);
        Assert.True(director.Expanded);

        var minimal = IslandMetrics.FrameFor(IslandMode.Idle, false, IslandOrientation.Horizontal, 1.0, 600, 300, IdleCapsuleStyle.Minimal);
        var clock = IslandMetrics.FrameFor(IslandMode.Idle, false, IslandOrientation.Horizontal, 1.0, 600, 300, IdleCapsuleStyle.Clock);
        var both = IslandMetrics.FrameFor(IslandMode.Idle, false, IslandOrientation.Horizontal, 1.0, 600, 300, IdleCapsuleStyle.ClockAndStats);
        Assert.True(minimal.Width < clock.Width && clock.Width < both.Width);
    }
}
