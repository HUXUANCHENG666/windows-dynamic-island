using DynamicIsland.Core.Media;

namespace DynamicIsland.Core.Island;

public enum EdgeGlowKind
{
    None,
    FileDrop,
    LiveTranslate,
    Charging,
    LowBattery,
    FocusTimer,
    MediaAccent
}

public readonly record struct EdgeGlowSample(EdgeGlowKind Kind, RgbColor Color, double Opacity, double SweepAngle);

/// <summary>
/// 决定胶囊轮廓当前的动态流光与状态呼吸：按优先级选取状态并计算平滑呼吸透明度与流光旋转角。
/// </summary>
public static class GlowPolicy
{
    public static readonly RgbColor FileDropColor = new(0x63, 0xD2, 0xFF);
    public static readonly RgbColor LiveTranslateColor = new(0x38, 0xBD, 0xF8);
    public static readonly RgbColor ChargingColor = new(0x34, 0xD3, 0x99);
    public static readonly RgbColor LowBatteryColor = new(0xF5, 0x9E, 0x0B);
    public static readonly RgbColor FocusTimerColor = new(0xFB, 0x92, 0x3C);

    public static EdgeGlowKind Choose(
        bool fileDragHover,
        bool liveTranslateOpen,
        bool chargingPulse,
        bool lowBattery,
        bool focusTimerRunning,
        bool mediaPlaying)
    {
        if (fileDragHover) return EdgeGlowKind.FileDrop;
        if (liveTranslateOpen) return EdgeGlowKind.LiveTranslate;
        if (chargingPulse) return EdgeGlowKind.Charging;
        if (lowBattery) return EdgeGlowKind.LowBattery;
        if (focusTimerRunning) return EdgeGlowKind.FocusTimer;
        if (mediaPlaying) return EdgeGlowKind.MediaAccent;
        return EdgeGlowKind.None;
    }

    public static EdgeGlowSample Sample(EdgeGlowKind kind, double phaseSeconds, RgbColor mediaAccent)
    {
        if (kind == EdgeGlowKind.None)
            return new(EdgeGlowKind.None, default, 0, 0);

        double wave = 0.5 + 0.5 * Math.Sin(phaseSeconds * SpeedOf(kind));
        double opacity = kind switch
        {
            EdgeGlowKind.FileDrop => 0.65 + 0.30 * wave,
            EdgeGlowKind.LiveTranslate => 0.36 + 0.32 * wave,
            EdgeGlowKind.Charging => 0.42 + 0.36 * wave,
            EdgeGlowKind.LowBattery => 0.40 + 0.38 * wave,
            EdgeGlowKind.FocusTimer => 0.28 + 0.26 * wave,
            EdgeGlowKind.MediaAccent => 0.22 + 0.18 * wave,
            _ => 0
        };
        var color = kind switch
        {
            EdgeGlowKind.FileDrop => FileDropColor,
            EdgeGlowKind.LiveTranslate => LiveTranslateColor,
            EdgeGlowKind.Charging => ChargingColor,
            EdgeGlowKind.LowBattery => LowBatteryColor,
            EdgeGlowKind.FocusTimer => FocusTimerColor,
            EdgeGlowKind.MediaAccent => mediaAccent,
            _ => default
        };
        double angle = (phaseSeconds * (kind == EdgeGlowKind.FileDrop ? 130 : 48)) % 360.0;
        return new(kind, color, opacity, angle);
    }

    static double SpeedOf(EdgeGlowKind kind) => kind switch
    {
        EdgeGlowKind.FileDrop => 5.2,
        EdgeGlowKind.LowBattery => 3.8,
        EdgeGlowKind.Charging => 3.2,
        EdgeGlowKind.LiveTranslate => 2.6,
        EdgeGlowKind.FocusTimer => 1.8,
        _ => 1.4
    };
}
