namespace DynamicIsland.Core.Island;

public enum IslandSkin
{
    Default,
    Acrylic,
    Glass
}

public enum PerformanceProfile
{
    Auto,
    Quality,
    PowerSave
}

public enum IdleCapsuleStyle
{
    Minimal,
    Clock,
    Stats,
    ClockAndStats
}

/// <summary>
/// 岛的大小、皮肤、翻译窗口尺寸与性能档位会记住。大小按 5% 一档，限制在 85% 到 140%。
/// 默认皮肤仍是原来的近黑实心，液态玻璃要用户自己选。
/// </summary>
public static class AppearancePolicy
{
    public const double DefaultScale = 1.00;
    public const double MinScale = 0.85;
    public const double MaxScale = 1.40;
    public const double ScaleStep = 0.05;
    public const string DefaultSkinSetting = "default";
    public const string AcrylicSkinSetting = "acrylic";
    public const string GlassSkinSetting = "glass";

    public const double DefaultLiveTranslateWidth = 600;
    public const double MinLiveTranslateWidth = 420;
    public const double MaxLiveTranslateWidth = 920;

    public const double DefaultLiveTranslateHeight = 300;
    public const double MinLiveTranslateHeight = 180;
    public const double MaxLiveTranslateHeight = 560;

    public const double LiveTranslateSizeStep = 10;

    public const string DefaultPerformanceSetting = "auto";
    public const string QualityPerformanceSetting = "quality";
    public const string PowerSavePerformanceSetting = "powersave";

    public const string MinimalIdleCapsuleSetting = "minimal";
    public const string ClockIdleCapsuleSetting = "clock";
    public const string StatsIdleCapsuleSetting = "stats";
    public const string BothIdleCapsuleSetting = "both";
    public const string DefaultIdleCapsuleSetting = ClockIdleCapsuleSetting;

    public static double ClampScale(double scale)
    {
        if (double.IsNaN(scale) || double.IsInfinity(scale))
            return DefaultScale;
        double clamped = Math.Clamp(scale, MinScale, MaxScale);
        double snapped = Math.Round(clamped / ScaleStep, MidpointRounding.AwayFromZero) * ScaleStep;
        snapped = Math.Round(snapped, 2);
        return Math.Clamp(snapped, MinScale, MaxScale);
    }

    public static double ClampLiveTranslateWidth(double width)
    {
        if (double.IsNaN(width) || double.IsInfinity(width) || width <= 0)
            return DefaultLiveTranslateWidth;
        double clamped = Math.Clamp(width, MinLiveTranslateWidth, MaxLiveTranslateWidth);
        return Math.Round(clamped / LiveTranslateSizeStep, MidpointRounding.AwayFromZero) * LiveTranslateSizeStep;
    }

    public static double ClampLiveTranslateHeight(double height)
    {
        if (double.IsNaN(height) || double.IsInfinity(height) || height <= 0)
            return DefaultLiveTranslateHeight;
        double clamped = Math.Clamp(height, MinLiveTranslateHeight, MaxLiveTranslateHeight);
        return Math.Round(clamped / LiveTranslateSizeStep, MidpointRounding.AwayFromZero) * LiveTranslateSizeStep;
    }

    public static int ToPercent(double scale) =>
        (int)Math.Round(ClampScale(scale) * 100);

    public static double FromPercent(double percent) =>
        ClampScale(percent / 100.0);

    public static IslandSkin ParseSkin(string? value)
    {
        if (string.Equals(value, GlassSkinSetting, StringComparison.OrdinalIgnoreCase))
            return IslandSkin.Glass;
        if (string.Equals(value, AcrylicSkinSetting, StringComparison.OrdinalIgnoreCase))
            return IslandSkin.Acrylic;
        return IslandSkin.Default;
    }

    public static string ToSetting(IslandSkin skin) => skin switch
    {
        IslandSkin.Glass => GlassSkinSetting,
        IslandSkin.Acrylic => AcrylicSkinSetting,
        _ => DefaultSkinSetting
    };

    public static bool IsTranslucent(IslandSkin skin) =>
        skin is IslandSkin.Glass or IslandSkin.Acrylic;

    public static PerformanceProfile ParsePerformance(string? value)
    {
        if (string.Equals(value, QualityPerformanceSetting, StringComparison.OrdinalIgnoreCase))
            return PerformanceProfile.Quality;
        if (string.Equals(value, PowerSavePerformanceSetting, StringComparison.OrdinalIgnoreCase))
            return PerformanceProfile.PowerSave;
        return PerformanceProfile.Auto;
    }

    public static string ToSetting(PerformanceProfile profile) => profile switch
    {
        PerformanceProfile.Quality => QualityPerformanceSetting,
        PerformanceProfile.PowerSave => PowerSavePerformanceSetting,
        _ => DefaultPerformanceSetting
    };

    public static IdleCapsuleStyle ParseIdleCapsule(string? value)
    {
        if (string.Equals(value, MinimalIdleCapsuleSetting, StringComparison.OrdinalIgnoreCase))
            return IdleCapsuleStyle.Minimal;
        if (string.Equals(value, StatsIdleCapsuleSetting, StringComparison.OrdinalIgnoreCase))
            return IdleCapsuleStyle.Stats;
        if (string.Equals(value, BothIdleCapsuleSetting, StringComparison.OrdinalIgnoreCase))
            return IdleCapsuleStyle.ClockAndStats;
        return IdleCapsuleStyle.Clock;
    }

    public static string ToSetting(IdleCapsuleStyle style) => style switch
    {
        IdleCapsuleStyle.Minimal => MinimalIdleCapsuleSetting,
        IdleCapsuleStyle.Stats => StatsIdleCapsuleSetting,
        IdleCapsuleStyle.ClockAndStats => BothIdleCapsuleSetting,
        _ => ClockIdleCapsuleSetting
    };

    public static void Sanitize(Settings.AppSettings settings)
    {
        if (settings is null)
            return;
        settings.IslandScale = ClampScale(settings.IslandScale);
        settings.IslandSkin = ToSetting(ParseSkin(settings.IslandSkin));
        settings.LiveTranslateWidth = ClampLiveTranslateWidth(settings.LiveTranslateWidth);
        settings.LiveTranslateHeight = ClampLiveTranslateHeight(settings.LiveTranslateHeight);
        settings.PerformanceMode = ToSetting(ParsePerformance(settings.PerformanceMode));
        settings.IdleCapsuleStyle = ToSetting(ParseIdleCapsule(settings.IdleCapsuleStyle));
        Settings.IdleToolsPolicy.Normalize(settings);
    }
}
