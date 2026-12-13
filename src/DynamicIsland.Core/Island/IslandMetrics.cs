namespace DynamicIsland.Core.Island;

public readonly record struct IslandFrame(double Width, double Height, double Radius, double CornerN);

/// <summary>
/// 所有尺寸的唯一来源，单位是 DIP（96 DPI 下的像素）。
/// 紧凑态是真胶囊（半径 = 高度的一半，n = 2）。
/// 展开的音乐卡用更大的连续圆角。音量和电量保持胶囊，像 iOS 的小型提示。
/// 顶边锚定：窗口里的岛从 TopMargin 往下长，左右从中心张开。
/// </summary>
public static class IslandMetrics
{
    public const double WindowWidth = 760;
    public const double WindowHeight = 400;
    public const double TopMargin = 8;
    public const double HitSlop = 14;

    public const double IdleCompactW = 130;
    public const double IdleCompactH = 37;
    public const double IdleCompactClockW = 160;
    public const double IdleCompactStatsW = 220;
    public const double IdleCompactBothW = 258;

    public const double IdleExpandedW = 468;
    public const double IdleExpandedH = 198;

    public const double MediaCompactW = 188;
    public const double MediaCompactH = 44;

    public const double MediaExpandedW = 428;
    public const double MediaExpandedH = 184;

    public const double TimerCompactW = 168;
    public const double TimerCompactH = 44;

    public const double TimerExpandedW = 340;
    public const double TimerExpandedH = 172;

    public const double VolumeW = 316;
    public const double VolumeH = 76;

    public const double BatteryW = 316;
    public const double BatteryH = 76;

    public const double ToastW = 400;
    public const double ToastH = 120;

    public const double TranslateW = 400;
    public const double TranslateH = 176;

    public const double CameraW = 392;
    public const double CameraH = 248;

    public const double LiveTranslateW = 600;
    public const double LiveTranslateH = 300;

    public const double ShelfW = 448;
    public const double ShelfH = 246;

    public const double ClipboardHistoryW = 440;
    public const double ClipboardHistoryH = 258;

    public const double QuickMenuW = 540;
    public const double QuickMenuH = 372;

    public const double VerticalWindowWidth = 420;
    public const double VerticalWindowHeight = 600;

    public const double VIdleCompactW = 37;
    public const double VIdleCompactH = 130;
    public const double VIdleExpandedW = 222;
    public const double VIdleExpandedH = 312;

    public const double VMediaCompactW = 56;
    public const double VMediaCompactH = 188;
    public const double VMediaExpandedW = 248;
    public const double VMediaExpandedH = 456;

    public const double VTimerCompactW = 56;
    public const double VTimerCompactH = 156;
    public const double VTimerExpandedW = 230;
    public const double VTimerExpandedH = 392;

    public const double VVolumeW = 176;
    public const double VVolumeH = 210;

    public const double VBatteryW = 176;
    public const double VBatteryH = 196;

    public const double VToastW = 220;
    public const double VToastH = 268;

    public const double VTranslateW = 236;
    public const double VTranslateH = 340;

    public const double VCameraW = 248;
    public const double VCameraH = 420;

    public const double VLiveTranslateW = 228;
    public const double VLiveTranslateH = 460;

    public const double VShelfW = 248;
    public const double VShelfH = 390;

    public const double VClipboardHistoryW = 248;
    public const double VClipboardHistoryH = 408;

    public const double VQuickMenuW = 340;
    public const double VQuickMenuH = 516;

    public static readonly IslandFrame StealthDot = new(12, 12, 6, 2);

    public static (double Width, double Height) HostDip(IslandOrientation orientation) =>
        HostDip(orientation, AppearancePolicy.DefaultScale);

    public static (double Width, double Height) HostDip(IslandOrientation orientation, double scale) =>
        HostDip(orientation, scale, LiveTranslateW, LiveTranslateH);

    public static (double Width, double Height) HostDip(
        IslandOrientation orientation,
        double scale,
        double liveTranslateWidth,
        double liveTranslateHeight)
    {
        scale = AppearancePolicy.ClampScale(scale);
        double liveW = AppearancePolicy.ClampLiveTranslateWidth(liveTranslateWidth);
        double liveH = AppearancePolicy.ClampLiveTranslateHeight(liveTranslateHeight);
        var (width, height) = orientation == IslandOrientation.Vertical
            ? (VerticalWindowWidth, Math.Max(VerticalWindowHeight, Math.Max(VLiveTranslateH, liveH) + 140))
            : (Math.Max(WindowWidth, liveW + 160), Math.Max(WindowHeight, liveH + 100));
        return (width * scale, height * scale);
    }

    public static IslandFrame FrameFor(IslandMode mode, bool expanded) =>
        FrameFor(mode, expanded, IslandOrientation.Horizontal);

    public static IslandFrame FrameFor(IslandMode mode, bool expanded, IslandOrientation orientation) =>
        FrameFor(mode, expanded, orientation, AppearancePolicy.DefaultScale);

    public static IslandFrame FrameFor(IslandMode mode, bool expanded, IslandOrientation orientation, double scale) =>
        FrameFor(mode, expanded, orientation, scale, LiveTranslateW, LiveTranslateH);

    public static IslandFrame FrameFor(
        IslandMode mode,
        bool expanded,
        IslandOrientation orientation,
        double scale,
        double liveTranslateWidth,
        double liveTranslateHeight,
        IdleCapsuleStyle idleStyle = IdleCapsuleStyle.Minimal)
    {
        var frame = orientation == IslandOrientation.Vertical
            ? Vertical(mode, expanded, liveTranslateHeight)
            : Horizontal(mode, expanded, liveTranslateWidth, liveTranslateHeight, idleStyle);
        return Scale(frame, scale);
    }

    public static IslandFrame ScaledDot(double scale) => Scale(StealthDot, scale);

    public static IslandFrame Scale(IslandFrame frame, double scale)
    {
        scale = AppearancePolicy.ClampScale(scale);
        if (Math.Abs(scale - 1) < 0.0001)
            return frame;
        return new IslandFrame(frame.Width * scale, frame.Height * scale, frame.Radius * scale, frame.CornerN);
    }

    static IslandFrame Horizontal(IslandMode mode, bool expanded, double liveTranslateWidth, double liveTranslateHeight, IdleCapsuleStyle idleStyle) => mode switch
    {
        IslandMode.Idle => expanded
            ? Card(IdleExpandedW, IdleExpandedH, 46, 4.25)
            : Pill(IdleCompactWidthFor(idleStyle), IdleCompactH),
        IslandMode.Media => expanded
            ? Card(MediaExpandedW, MediaExpandedH, 52, 4.5)
            : Pill(MediaCompactW, MediaCompactH),
        IslandMode.Timer => expanded
            ? Card(TimerExpandedW, TimerExpandedH, 50, 4.4)
            : Pill(TimerCompactW, TimerCompactH),
        IslandMode.Volume => Pill(VolumeW, VolumeH),
        IslandMode.Battery => Pill(BatteryW, BatteryH),
        IslandMode.Toast => Card(ToastW, ToastH, 40, 3.3),
        IslandMode.Translate => Card(TranslateW, TranslateH, 42, 4.1),
        IslandMode.Camera => Card(CameraW, CameraH, 48, 4.4),
        IslandMode.LiveTranslate => Card(
            AppearancePolicy.ClampLiveTranslateWidth(liveTranslateWidth),
            AppearancePolicy.ClampLiveTranslateHeight(liveTranslateHeight),
            42, 4.1),
        IslandMode.Shelf => Card(ShelfW, ShelfH, 42, 4.1),
        IslandMode.ClipboardHistory => Card(ClipboardHistoryW, ClipboardHistoryH, 42, 4.1),
        IslandMode.QuickMenu => Card(QuickMenuW, QuickMenuH, 38, 4.2),
        _ => Pill(IdleCompactW, IdleCompactH)
    };

    static double IdleCompactWidthFor(IdleCapsuleStyle style) => style switch
    {
        IdleCapsuleStyle.Clock => IdleCompactClockW,
        IdleCapsuleStyle.Stats => IdleCompactStatsW,
        IdleCapsuleStyle.ClockAndStats => IdleCompactBothW,
        _ => IdleCompactW
    };

    static IslandFrame Vertical(IslandMode mode, bool expanded, double liveTranslateHeight) => mode switch
    {
        IslandMode.Idle => expanded
            ? Card(VIdleExpandedW, VIdleExpandedH, 40, 4.25)
            : Capsule(VIdleCompactW, VIdleCompactH),
        IslandMode.Media => expanded
            ? Card(VMediaExpandedW, VMediaExpandedH, 44, 4.5)
            : Capsule(VMediaCompactW, VMediaCompactH),
        IslandMode.Timer => expanded
            ? Card(VTimerExpandedW, VTimerExpandedH, 42, 4.4)
            : Capsule(VTimerCompactW, VTimerCompactH),
        IslandMode.Volume => Capsule(VVolumeW, VVolumeH),
        IslandMode.Battery => Capsule(VBatteryW, VBatteryH),
        IslandMode.Toast => Card(VToastW, VToastH, 36, 3.3),
        IslandMode.Translate => Card(VTranslateW, VTranslateH, 40, 4.1),
        IslandMode.Camera => Card(VCameraW, VCameraH, 44, 4.4),
        IslandMode.LiveTranslate => Card(
            VLiveTranslateW,
            Math.Clamp(AppearancePolicy.ClampLiveTranslateHeight(liveTranslateHeight) + 160, 340, 660),
            40, 4.1),
        IslandMode.Shelf => Card(VShelfW, VShelfH, 40, 4.1),
        IslandMode.ClipboardHistory => Card(VClipboardHistoryW, VClipboardHistoryH, 40, 4.1),
        IslandMode.QuickMenu => Card(VQuickMenuW, VQuickMenuH, 38, 4.2),
        _ => Pill(VIdleCompactW, VIdleCompactH)
    };

    static IslandFrame Pill(double w, double h) => Capsule(w, h);

    static IslandFrame Capsule(double w, double h) => new(w, h, Math.Min(w, h) / 2.0, 2.0);

    static IslandFrame Card(double w, double h, double radius, double n) =>
        new(w, h, Math.Min(radius, Math.Min(w, h) / 2.0), n);
}
