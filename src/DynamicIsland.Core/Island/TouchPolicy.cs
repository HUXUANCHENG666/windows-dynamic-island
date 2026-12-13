namespace DynamicIsland.Core.Island;

public enum PointerKind
{
    Mouse,
    Touch,
    Pen
}

public enum TouchSwipeAction
{
    None,
    Collapse,
    MediaPrevious,
    MediaNext
}

/// <summary>
/// 触屏输入识别与手势判定纯逻辑：
/// - 基于 Win32 GetMessageExtraInfo 签名区分真实鼠标、手指触控与触控笔；
/// - 为手指触控提供防抖拖拽阈值与长按呼出菜单时长；
/// - 为展开态提供“向停靠边缘轻扫收起”与“媒体卡左右滑动切歌”手势判定。
/// </summary>
public static class TouchPolicy
{
    const long PenOrTouchMask = 0xFFFFFF00L;
    const long PenOrTouchSignature = 0xFF515700L;
    const long TouchFlag = 0x80L;

    public static readonly TimeSpan LongPressDuration = TimeSpan.FromMilliseconds(420);
    public static readonly TimeSpan TouchOutsideCollapseDelay = TimeSpan.FromMilliseconds(120);
    public static readonly TimeSpan DoubleClickWindow = TimeSpan.FromMilliseconds(380);
    public static readonly TimeSpan TouchDoubleTapWait = TimeSpan.FromMilliseconds(240);

    public static bool IsDoubleClick(
        DateTime previousUtc,
        double prevX,
        double prevY,
        DateTime currentUtc,
        double x,
        double y,
        double dpi)
    {
        if (previousUtc == default)
            return false;
        var dt = currentUtc - previousUtc;
        if (dt < TimeSpan.Zero || dt > DoubleClickWindow)
            return false;
        double maxDist = 14.0 * Math.Max(0.75, dpi);
        double dx = x - prevX;
        double dy = y - prevY;
        return dx * dx + dy * dy <= maxDist * maxDist;
    }

    public static PointerKind ClassifyExtraInfo(long extraInfo)
    {
        if ((extraInfo & PenOrTouchMask) != PenOrTouchSignature)
            return PointerKind.Mouse;
        return (extraInfo & TouchFlag) != 0 ? PointerKind.Touch : PointerKind.Pen;
    }

    /// <summary>物理像素拖拽启动阈值：触屏容忍指腹按压微抖，避免把轻点误判成拖岛。</summary>
    public static double DragThresholdPixels(PointerKind kind, double dpi)
    {
        double scale = Math.Max(0.75, dpi);
        double dip = kind switch
        {
            PointerKind.Touch => 15.0,
            PointerKind.Pen => 9.0,
            _ => 6.0
        };
        return dip * scale;
    }

    /// <summary>判定触屏在展开卡片上的一次快速滑动是否属于收起或切歌手势。</summary>
    public static TouchSwipeAction ClassifyExpandedSwipe(
        DockAnchor anchor,
        IslandMode mode,
        double dxDip,
        double dyDip,
        double elapsedSeconds)
    {
        if (elapsedSeconds <= 0 || elapsedSeconds > 0.42)
            return TouchSwipeAction.None;

        double absX = Math.Abs(dxDip);
        double absY = Math.Abs(dyDip);

        // 1. 朝当前停靠边缘快速轻扫 -> 收起（与拖向其他边缘方向相反，永不冲突）
        const double collapseThreshold = 34.0;
        bool towardEdge = anchor switch
        {
            DockAnchor.TopLeft or DockAnchor.TopCenter or DockAnchor.TopRight =>
                dyDip <= -collapseThreshold && absY > absX * 1.25,
            DockAnchor.BottomLeft or DockAnchor.BottomCenter or DockAnchor.BottomRight =>
                dyDip >= collapseThreshold && absY > absX * 1.25,
            DockAnchor.LeftCenter =>
                dxDip <= -collapseThreshold && absX > absY * 1.25,
            DockAnchor.RightCenter =>
                dxDip >= collapseThreshold && absX > absY * 1.25,
            _ => false
        };
        if (towardEdge)
            return TouchSwipeAction.Collapse;

        // 2. 展开媒体卡上横向轻扫 -> 切歌（仅水平主导且不与左右停靠边缘收起冲突）
        if (mode == IslandMode.Media && absX >= 44.0 && absX > absY * 1.6)
            return dxDip < 0 ? TouchSwipeAction.MediaNext : TouchSwipeAction.MediaPrevious;

        return TouchSwipeAction.None;
    }
}
