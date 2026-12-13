using System.Text.Json;
using System.Text.Json.Serialization;
using DynamicIsland.Core.Island;

namespace DynamicIsland.Core.Settings;

public sealed class TimerState
{
    public string Mode { get; set; } = "stopwatch";
    public double CountdownMinutes { get; set; } = 25;
    public double AccumulatedSeconds { get; set; }
    public long? RunningSinceUnixMs { get; set; }
    public bool Completed { get; set; }
    public bool Pinned { get; set; }
}

public sealed class MonitorDock
{
    public string DeviceName { get; set; } = "";
    public string Anchor { get; set; } = "TopCenter";
}

public sealed class AppSettings
{
    public string? MonitorDeviceName { get; set; }
    public TimerState Timer { get; set; } = new();
    public bool Stealth { get; set; }
    public List<string> HideProcesses { get; set; } = new();
    public List<MonitorDock> Docks { get; set; } = new();
    public string TranslateDirection { get; set; } = "auto";

    /// <summary>实时翻译的音源语言：auto 跟随识别结果，其余为 en/ja/ko/zh 等，同时用于识别。</summary>
    public string LiveSourceLanguage { get; set; } = "auto";

    /// <summary>实时翻译要译成的语言，必填；zh-CN 为简体中文。</summary>
    public string LiveTargetLanguage { get; set; } = "zh-CN";

    /// <summary>实时翻译用的接口：default 为 MyMemory，custom 为 OpenAI 兼容的对话接口。会记住。</summary>
    public string TranslateApi { get; set; } = "default";

    /// <summary>自定义接口的基础地址，例如 https://api.example.com/v1。</summary>
    public string? TranslateApiUrl { get; set; }

    public string? TranslateApiModel { get; set; }

    public string? TranslateApiKey { get; set; }

    public Dictionary<string, TranslateProviderProfile> TranslateProviders { get; set; } = new();

    /// <summary>整个岛的缩放，1 为设计尺寸。会记住。</summary>
    public double IslandScale { get; set; } = AppearancePolicy.DefaultScale;

    /// <summary>岛的皮肤：default 为原来的近黑实心，glass 为液态玻璃。会记住。</summary>
    public string IslandSkin { get; set; } = AppearancePolicy.DefaultSkinSetting;

    /// <summary>实时翻译窗口自定义宽度（DIP，420~920）。会记住。</summary>
    public double LiveTranslateWidth { get; set; } = AppearancePolicy.DefaultLiveTranslateWidth;

    /// <summary>实时翻译窗口自定义高度（DIP，180~560）。会记住。</summary>
    public double LiveTranslateHeight { get; set; } = AppearancePolicy.DefaultLiveTranslateHeight;

    /// <summary>性能档位：auto（自动识别核显/独显）、quality（高画质）、powersave（核显节能）。会记住。</summary>
    public string PerformanceMode { get; set; } = AppearancePolicy.DefaultPerformanceSetting;

    /// <summary>空闲紧凑胶囊表现形式：minimal（纯胶囊）、clock（精简时钟）、stats（系统监控）、both（时钟+监控）。</summary>
    public string IdleCapsuleStyle { get; set; } = AppearancePolicy.DefaultIdleCapsuleSetting;

    /// <summary>专辑封面动态氛围光晕开关。</summary>
    public bool ShowAmbientGlow { get; set; } = true;

    /// <summary>充电/翻译/专注/拖放时的动态边缘呼吸流光开关。</summary>
    public bool ShowEdgeGlow { get; set; } = true;

    /// <summary>展开待机卡片中快捷工具的自定义排序 ID 列表。</summary>
    public List<string>? IdleToolOrder { get; set; }

    /// <summary>展开待机卡片中已隐藏的快捷工具 ID 列表。</summary>
    public List<string>? HiddenIdleTools { get; set; }

    /// <summary>用户希望在岛上显示通知中心。默认关，允许之后才会去读。</summary>
    public bool NotificationCenter { get; set; }

    /// <summary>第一次打开时已经在岛上说明过权限。拒绝之后不再重复那句介绍。</summary>
    public bool NotificationCenterExplained { get; set; }
}

public static class SettingsJson
{
    static readonly JsonSerializerOptions Options = new()
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true
    };

    public static string Serialize(AppSettings settings) => JsonSerializer.Serialize(settings, Options);

    public static AppSettings Deserialize(string json)
    {
        try
        {
            var settings = JsonSerializer.Deserialize<AppSettings>(json, Options) ?? new AppSettings();
            AppearancePolicy.Sanitize(settings);
            return settings;
        }
        catch (JsonException)
        {
            return new AppSettings();
        }
    }
}

public sealed class TranslateProviderProfile
{
    public string? Url { get; set; }
    public string? Key { get; set; }
    public string? Region { get; set; }
}
