namespace DynamicIsland.Core.Settings;

public enum IdleToolKind
{
    Stopwatch,
    Focus,
    Camera,
    LiveTranslate,
    Shelf,
    Clipboard
}

public readonly record struct IdleToolSlot(IdleToolKind Kind, bool Visible);

/// <summary>
/// 展开待机卡片下方快捷工具的自定义策略：支持显隐开关、自定义前后排位与重置默认。
/// </summary>
public static class IdleToolsPolicy
{
    public static readonly IReadOnlyList<IdleToolKind> DefaultOrder =
    [
        IdleToolKind.Stopwatch,
        IdleToolKind.Focus,
        IdleToolKind.Camera,
        IdleToolKind.LiveTranslate,
        IdleToolKind.Shelf,
        IdleToolKind.Clipboard
    ];

    public static string IdOf(IdleToolKind kind) => kind switch
    {
        IdleToolKind.Stopwatch => "stopwatch",
        IdleToolKind.Focus => "focus",
        IdleToolKind.Camera => "camera",
        IdleToolKind.LiveTranslate => "translate",
        IdleToolKind.Shelf => "shelf",
        IdleToolKind.Clipboard => "clipboard",
        _ => "stopwatch"
    };

    public static string LabelOf(IdleToolKind kind) => kind switch
    {
        IdleToolKind.Stopwatch => "秒表",
        IdleToolKind.Focus => "专注",
        IdleToolKind.Camera => "摄像头",
        IdleToolKind.LiveTranslate => "翻译",
        IdleToolKind.Shelf => "暂存",
        IdleToolKind.Clipboard => "剪贴板",
        _ => "秒表"
    };

    public static bool TryParse(string? id, out IdleToolKind kind)
    {
        switch (id?.Trim().ToLowerInvariant())
        {
            case "stopwatch": kind = IdleToolKind.Stopwatch; return true;
            case "focus": kind = IdleToolKind.Focus; return true;
            case "camera": kind = IdleToolKind.Camera; return true;
            case "translate":
            case "livetranslate": kind = IdleToolKind.LiveTranslate; return true;
            case "shelf": kind = IdleToolKind.Shelf; return true;
            case "clipboard": kind = IdleToolKind.Clipboard; return true;
            default: kind = default; return false;
        }
    }

    public static IReadOnlyList<IdleToolSlot> Normalize(AppSettings settings)
    {
        var order = new List<IdleToolKind>(DefaultOrder.Count);
        var seen = new HashSet<IdleToolKind>();
        if (settings.IdleToolOrder is { Count: > 0 } saved)
        {
            foreach (var raw in saved)
            {
                if (TryParse(raw, out var kind) && seen.Add(kind))
                    order.Add(kind);
            }
        }
        foreach (var kind in DefaultOrder)
        {
            if (seen.Add(kind))
                order.Add(kind);
        }

        var hidden = new HashSet<IdleToolKind>();
        if (settings.HiddenIdleTools is { Count: > 0 } savedHidden)
        {
            foreach (var raw in savedHidden)
            {
                if (TryParse(raw, out var kind))
                    hidden.Add(kind);
            }
        }

        settings.IdleToolOrder = order.Select(IdOf).ToList();
        settings.HiddenIdleTools = hidden.Select(IdOf).ToList();

        return order.Select(kind => new IdleToolSlot(kind, !hidden.Contains(kind))).ToArray();
    }

    public static IReadOnlyList<IdleToolKind> VisibleTools(AppSettings settings) =>
        Normalize(settings).Where(s => s.Visible).Select(s => s.Kind).ToArray();

    public static IReadOnlyList<IdleToolSlot> SetVisible(AppSettings settings, IdleToolKind kind, bool visible)
    {
        var slots = Normalize(settings);
        var hidden = new HashSet<IdleToolKind>(slots.Where(s => !s.Visible).Select(s => s.Kind));
        if (visible) hidden.Remove(kind);
        else hidden.Add(kind);
        settings.HiddenIdleTools = hidden.Select(IdOf).ToList();
        return Normalize(settings);
    }

    public static IReadOnlyList<IdleToolSlot> Move(AppSettings settings, IdleToolKind kind, int delta)
    {
        var slots = Normalize(settings);
        var order = slots.Select(s => s.Kind).ToList();
        int idx = order.IndexOf(kind);
        if (idx < 0 || delta == 0)
            return slots;
        int next = Math.Clamp(idx + delta, 0, order.Count - 1);
        if (next == idx)
            return slots;
        order.RemoveAt(idx);
        order.Insert(next, kind);
        settings.IdleToolOrder = order.Select(IdOf).ToList();
        return Normalize(settings);
    }

    public static IReadOnlyList<IdleToolSlot> Reset(AppSettings settings)
    {
        settings.IdleToolOrder = DefaultOrder.Select(IdOf).ToList();
        settings.HiddenIdleTools = new List<string>();
        return Normalize(settings);
    }
}
