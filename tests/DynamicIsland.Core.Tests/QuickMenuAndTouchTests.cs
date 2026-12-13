using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;

namespace DynamicIsland.Core.Tests;

public sealed class QuickMenuAndTouchTests
{
    [Fact]
    public void TouchPolicy_ClassifiesWin32ExtraInfoCorrectly()
    {
        Assert.Equal(PointerKind.Mouse, TouchPolicy.ClassifyExtraInfo(0));
        Assert.Equal(PointerKind.Touch, TouchPolicy.ClassifyExtraInfo(0xFF515780L));
        Assert.Equal(PointerKind.Touch, TouchPolicy.ClassifyExtraInfo(0xFF51578FL));
        Assert.Equal(PointerKind.Pen, TouchPolicy.ClassifyExtraInfo(0xFF515700L));
        Assert.Equal(PointerKind.Pen, TouchPolicy.ClassifyExtraInfo(0xFF515705L));
    }

    [Fact]
    public void TouchPolicy_ScalesDragThresholdByPointerKindAndDpi()
    {
        double mouse1x = TouchPolicy.DragThresholdPixels(PointerKind.Mouse, 1.0);
        double pen1x = TouchPolicy.DragThresholdPixels(PointerKind.Pen, 1.0);
        double touch1x = TouchPolicy.DragThresholdPixels(PointerKind.Touch, 1.0);
        double touch2x = TouchPolicy.DragThresholdPixels(PointerKind.Touch, 2.0);

        Assert.True(mouse1x < pen1x && pen1x < touch1x);
        Assert.Equal(touch1x * 2, touch2x, precision: 3);
    }

    [Fact]
    public void TouchPolicy_ClassifiesCollapseAndMediaSwipesWithoutConflict()
    {
        // 四边停靠：向停靠边缘快扫触发收起
        Assert.Equal(TouchSwipeAction.Collapse, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.TopCenter, IslandMode.Idle, 4, -42, 0.18));
        Assert.Equal(TouchSwipeAction.Collapse, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.BottomCenter, IslandMode.QuickMenu, -3, 45, 0.20));
        Assert.Equal(TouchSwipeAction.Collapse, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.LeftCenter, IslandMode.Idle, -40, 6, 0.16));
        Assert.Equal(TouchSwipeAction.Collapse, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.RightCenter, IslandMode.Media, 44, -5, 0.15));

        // 远离停靠边缘拖动不误判成收起（留给拖岛换边）
        Assert.Equal(TouchSwipeAction.None, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.TopCenter, IslandMode.Idle, 0, 52, 0.18));

        // 顶部停靠展开媒体卡左右滑动切歌
        Assert.Equal(TouchSwipeAction.MediaNext, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.TopCenter, IslandMode.Media, -60, 4, 0.18));
        Assert.Equal(TouchSwipeAction.MediaPrevious, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.TopCenter, IslandMode.Media, 58, -6, 0.18));

        // 超过手势时窗的长拖不触发快扫
        Assert.Equal(TouchSwipeAction.None, TouchPolicy.ClassifyExpandedSwipe(DockAnchor.TopCenter, IslandMode.Media, -80, 0, 0.65));
    }

    [Fact]
    public void IslandDirector_QuickMenuOpensEvenWhenStealthAndRestoresState()
    {
        var director = new IslandDirector();
        var t0 = new DateTime(2026, 12, 13, 12, 0, 0, DateTimeKind.Utc);

        director.SetOccluded(true, t0);
        Assert.True(director.ShowAsDot);

        director.ToggleQuickMenu(t0, fromTouch: true);
        Assert.True(director.QuickMenuOpen);
        Assert.Equal(IslandMode.QuickMenu, director.Mode);
        Assert.True(director.Expanded);
        Assert.False(director.ShowAsDot);

        // 再次切换关闭后恢复到隐身小点
        director.ToggleQuickMenu(t0.AddMilliseconds(200), fromTouch: true);
        Assert.False(director.QuickMenuOpen);
        Assert.False(director.Expanded);
        Assert.True(director.ShowAsDot);

        var hFrame = IslandMetrics.FrameFor(IslandMode.QuickMenu, true, IslandOrientation.Horizontal);
        var vFrame = IslandMetrics.FrameFor(IslandMode.QuickMenu, true, IslandOrientation.Vertical);
        Assert.True(hFrame.Width > hFrame.Height);
        Assert.True(vFrame.Height > vFrame.Width);
    }

    [Fact]
    public void IslandDirector_TouchTapTogglesExpandAndCollapseWithoutHoverStuck()
    {
        var director = new IslandDirector();
        var t0 = new DateTime(2026, 12, 13, 12, 0, 0, DateTimeKind.Utc);

        director.Tap(t0);
        Assert.True(director.Expanded);
        Assert.True(director.TouchSession);
        Assert.False(director.PointerInside);

        // 触屏再点一次背景直接收起，不会因虚拟光标滞留卡在展开态
        director.Tap(t0.AddMilliseconds(300));
        Assert.False(director.Expanded);
        Assert.False(director.TouchSession);
    }

    [Fact]
    public void IdleToolsPolicy_SupportsShowHideReorderResetAndJsonRoundTrip()
    {
        var settings = new AppSettings();
        var initial = IdleToolsPolicy.VisibleTools(settings);
        Assert.Equal(IdleToolsPolicy.DefaultOrder, initial);

        // 隐藏摄像头与秒表，并把剪贴板移到第一位
        IdleToolsPolicy.SetVisible(settings, IdleToolKind.Camera, false);
        IdleToolsPolicy.SetVisible(settings, IdleToolKind.Stopwatch, false);
        IdleToolsPolicy.Move(settings, IdleToolKind.Clipboard, -5);

        var visible = IdleToolsPolicy.VisibleTools(settings);
        Assert.Equal(4, visible.Count);
        Assert.Equal(IdleToolKind.Clipboard, visible[0]);
        Assert.DoesNotContain(IdleToolKind.Camera, visible);
        Assert.DoesNotContain(IdleToolKind.Stopwatch, visible);

        // JSON 持久化后再读回保持自定义顺序与显隐
        var restored = SettingsJson.Deserialize(SettingsJson.Serialize(settings));
        Assert.Equal(visible, IdleToolsPolicy.VisibleTools(restored));

        // 重置恢复默认 6 项顺序
        IdleToolsPolicy.Reset(restored);
        Assert.Equal(IdleToolsPolicy.DefaultOrder, IdleToolsPolicy.VisibleTools(restored));
    }

    [Fact]
    public void DoubleClickAndPreferIdleHome_SwitchesAndRemembersUntilToggledOrPlaybackChanges()
    {
        var t0 = new DateTime(2026, 12, 13, 12, 30, 0, DateTimeKind.Utc);
        Assert.True(TouchPolicy.IsDoubleClick(t0, 100, 100, t0.AddMilliseconds(220), 108, 106, 1.0));
        Assert.False(TouchPolicy.IsDoubleClick(t0, 100, 100, t0.AddMilliseconds(500), 100, 100, 1.0));
        Assert.False(TouchPolicy.IsDoubleClick(t0, 100, 100, t0.AddMilliseconds(150), 130, 100, 1.0));

        var director = new IslandDirector();
        director.SetAmbient(AmbientKind.Media);
        director.Click(t0);
        Assert.Equal(IslandMode.Media, director.Mode);
        Assert.True(director.CanToggleHomeView);

        // 双击空白区切回原主界面
        Assert.True(director.ToggleHomeView());
        Assert.True(director.PreferIdleHome);
        Assert.Equal(IslandMode.Idle, director.Mode);

        // 收起后再展开仍记忆在原主界面
        director.CollapseNow(t0.AddMilliseconds(100));
        Assert.False(director.Expanded);
        Assert.Equal(IslandMode.Idle, director.Mode);
        director.Click(t0.AddMilliseconds(500));
        Assert.Equal(IslandMode.Idle, director.Mode);

        // 收起态收到音量提示后，结束依然回到记忆的原主界面
        director.CollapseNow(t0.AddMilliseconds(900));
        director.PushNotice(IslandMode.Volume, t0.AddSeconds(1), TimeSpan.FromMilliseconds(500));
        Assert.Equal(IslandMode.Volume, director.Mode);
        director.Tick(t0.AddSeconds(2));
        Assert.Equal(IslandMode.Idle, director.Mode);
        director.Click(t0.AddSeconds(2.1));
        Assert.Equal(IslandMode.Idle, director.Mode);

        // 再次双击切回播放卡片
        Assert.True(director.ToggleHomeView());
        Assert.False(director.PreferIdleHome);
        Assert.Equal(IslandMode.Media, director.Mode);

        // 再次切回原主界面后，若播放状态/切歌变化则自动恢复播放界面
        Assert.True(director.ToggleHomeView());
        Assert.Equal(IslandMode.Idle, director.Mode);
        director.NotifyPlaybackChanged();
        Assert.False(director.PreferIdleHome);
        Assert.Equal(IslandMode.Media, director.Mode);
    }
}
