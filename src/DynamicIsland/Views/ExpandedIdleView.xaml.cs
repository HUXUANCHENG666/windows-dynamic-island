using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.SystemState;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class ExpandedIdleView : UserControl
{
    static readonly CultureInfo Chinese = CultureInfo.GetCultureInfo("zh-CN");
    readonly HoverFill _menuLook = new();
    readonly HoverFill _stopwatchLook = new();
    readonly HoverFill _focusLook = new();
    readonly HoverFill _cameraLook = new();
    readonly HoverFill _translateLook = new();
    readonly HoverFill _shelfLook = new();
    readonly HoverFill _clipboardLook = new();
    bool _vertical;
    SystemSnapshot _lastStats = SystemSnapshot.Empty;

    public event EventHandler? StopwatchRequested;
    public event EventHandler? FocusRequested;
    public event EventHandler? CameraRequested;
    public event EventHandler? LiveTranslateRequested;
    public event EventHandler? ShelfRequested;
    public event EventHandler? ClipboardHistoryRequested;
    public event EventHandler? MenuRequested;

    public ExpandedIdleView()
    {
        InitializeComponent();
        Clock.FontFamily = new FontFamily(IslandFonts.Display);
        Date.FontFamily = new FontFamily(IslandFonts.Ui);
        MenuGlyph.FontFamily = Date.FontFamily;
        StatsLine.FontFamily = Date.FontFamily;
        StopwatchText.FontFamily = Date.FontFamily;
        CameraText.FontFamily = Date.FontFamily;
        TranslateText.FontFamily = Date.FontFamily;
        FocusText.FontFamily = Date.FontFamily;
        ShelfText.FontFamily = Date.FontFamily;
        ClipboardText.FontFamily = Date.FontFamily;

        Clock.Foreground = Theme.Title;
        Date.Foreground = Theme.Artist;
        MenuGlyph.Foreground = Theme.Title;
        StatsLine.Foreground = Theme.Artist;
        StopwatchText.Foreground = Theme.Title;
        CameraText.Foreground = Theme.Title;
        TranslateText.Foreground = Theme.Title;
        FocusText.Foreground = Theme.Title;
        ShelfText.Foreground = Theme.Title;
        ClipboardText.Foreground = Theme.Title;

        StopwatchIcon.Data = Geometry.Parse(Glyphs.Stopwatch);
        StopwatchIcon.Stroke = Theme.Title;
        CameraIcon.Data = Geometry.Parse(Glyphs.Camera);
        CameraIcon.Stroke = Theme.Title;
        TranslateIcon.Data = Geometry.Parse(Glyphs.Translate);
        TranslateIcon.Stroke = Theme.Title;
        FocusIcon.Data = Geometry.Parse(Glyphs.Focus);
        FocusIcon.Stroke = Theme.Title;

        Ui.Hover(MenuButton, _menuLook);
        Ui.Hover(Stopwatch, _stopwatchLook);
        Ui.Hover(CameraChip, _cameraLook);
        Ui.Hover(TranslateChip, _translateLook);
        Ui.Hover(FocusChip, _focusLook);
        Ui.Hover(ShelfChip, _shelfLook);
        Ui.Hover(ClipboardChip, _clipboardLook);
        ApplySkin(IslandSkin.Default);

        MenuButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; MenuRequested?.Invoke(this, EventArgs.Empty); };
        Stopwatch.MouseLeftButtonUp += (_, e) => { e.Handled = true; StopwatchRequested?.Invoke(this, EventArgs.Empty); };
        CameraChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; CameraRequested?.Invoke(this, EventArgs.Empty); };
        TranslateChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; LiveTranslateRequested?.Invoke(this, EventArgs.Empty); };
        FocusChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; FocusRequested?.Invoke(this, EventArgs.Empty); };
        ShelfChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; ShelfRequested?.Invoke(this, EventArgs.Empty); };
        ClipboardChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; ClipboardHistoryRequested?.Invoke(this, EventArgs.Empty); };
    }

    public void ApplySkin(IslandSkin skin)
    {
        bool glass = AppearancePolicy.IsTranslucent(skin);
        StatsBadge.Background = glass ? Theme.GlassKey : Theme.Chip;
        StatsBadge.BorderBrush = glass ? Theme.GlassKeyStroke : Brushes.Transparent;
        StatsBadge.BorderThickness = glass ? new Thickness(1) : new Thickness(0);

        StyleChip(MenuButton, _menuLook, glass);
        StyleChip(Stopwatch, _stopwatchLook, glass);
        StyleChip(FocusChip, _focusLook, glass);
        StyleChip(CameraChip, _cameraLook, glass);
        StyleChip(TranslateChip, _translateLook, glass);
        StyleChip(ShelfChip, _shelfLook, glass);
        StyleChip(ClipboardChip, _clipboardLook, glass);
    }

    public void SetClock(DateTime now)
    {
        Ui.Text(Clock, now.ToString("HH:mm", Chinese));
        Ui.Text(Date, now.ToString("M月d日 dddd", Chinese));
    }

    public void SetSystemStats(SystemSnapshot stats)
    {
        _lastStats = stats;
        Ui.Text(StatsLine, _vertical ? SystemStatsFormat.CompactCapsule(stats) : SystemStatsFormat.DetailedBar(stats));
    }

    public void SetCounts(int shelfCount, int clipboardCount)
    {
        Ui.Text(ShelfText, shelfCount > 0 ? $"暂存 {shelfCount}" : "暂存");
        Ui.Text(ClipboardText, clipboardCount > 0 ? $"剪贴板 {clipboardCount}" : "剪贴板");
    }

    public void SetVertical(bool vertical)
    {
        _vertical = vertical;
        Actions.Orientation = Orientation.Horizontal;
        Clock.FontSize = vertical ? 31 : 36;
        StatsBadge.Visibility = Visibility.Visible;
        Ui.Text(StatsLine, _vertical ? SystemStatsFormat.CompactCapsule(_lastStats) : SystemStatsFormat.DetailedBar(_lastStats));
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(MenuButton, screenPoint) || Hit(Actions, screenPoint);
    }

    static void StyleChip(Border border, HoverFill fill, bool glass)
    {
        if (glass)
        {
            fill.Normal = Theme.GlassKey;
            fill.Hover = Theme.GlassKeyHover;
            fill.Pressed = Theme.GlassKeyPress;
            border.BorderBrush = Theme.GlassKeyStroke;
            border.BorderThickness = new Thickness(1);
        }
        else
        {
            fill.Normal = Theme.Chip;
            fill.Hover = Theme.ChipHover;
            fill.Pressed = Theme.Hover;
            border.BorderBrush = Brushes.Transparent;
            border.BorderThickness = new Thickness(0);
        }
        Ui.Paint(border, fill);
    }

    static bool Hit(FrameworkElement el, Point screenPoint)
    {
        if (!el.IsVisible || el.ActualWidth < 1 || el.ActualHeight < 1)
            return false;
        try
        {
            var local = el.PointFromScreen(screenPoint);
            return local.X >= 0 && local.Y >= 0 && local.X <= el.ActualWidth && local.Y <= el.ActualHeight;
        }
        catch { return false; }
    }
}
