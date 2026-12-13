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
    bool _vertical;
    SystemSnapshot _lastStats = SystemSnapshot.Empty;

    public event EventHandler? StopwatchRequested;
    public event EventHandler? FocusRequested;
    public event EventHandler? CameraRequested;
    public event EventHandler? LiveTranslateRequested;
    public event EventHandler? ShelfRequested;
    public event EventHandler? ClipboardHistoryRequested;

    public ExpandedIdleView()
    {
        InitializeComponent();
        Clock.FontFamily = new FontFamily(IslandFonts.Display);
        Date.FontFamily = new FontFamily(IslandFonts.Ui);
        StatsLine.FontFamily = Date.FontFamily;
        StopwatchText.FontFamily = Date.FontFamily;
        CameraText.FontFamily = Date.FontFamily;
        TranslateText.FontFamily = Date.FontFamily;
        FocusText.FontFamily = Date.FontFamily;
        ShelfText.FontFamily = Date.FontFamily;
        ClipboardText.FontFamily = Date.FontFamily;

        Clock.Foreground = Theme.Title;
        Date.Foreground = Theme.Artist;
        StatsLine.Foreground = Theme.Artist;
        StatsBadge.Background = Theme.Chip;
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

        Ui.Hover(Stopwatch, Theme.Chip, Theme.ChipHover);
        Ui.Hover(CameraChip, Theme.Chip, Theme.ChipHover);
        Ui.Hover(TranslateChip, Theme.Chip, Theme.ChipHover);
        Ui.Hover(FocusChip, Theme.Chip, Theme.ChipHover);
        Ui.Hover(ShelfChip, Theme.Chip, Theme.ChipHover);
        Ui.Hover(ClipboardChip, Theme.Chip, Theme.ChipHover);

        Stopwatch.MouseLeftButtonUp += (_, e) => { e.Handled = true; StopwatchRequested?.Invoke(this, EventArgs.Empty); };
        CameraChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; CameraRequested?.Invoke(this, EventArgs.Empty); };
        TranslateChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; LiveTranslateRequested?.Invoke(this, EventArgs.Empty); };
        FocusChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; FocusRequested?.Invoke(this, EventArgs.Empty); };
        ShelfChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; ShelfRequested?.Invoke(this, EventArgs.Empty); };
        ClipboardChip.MouseLeftButtonUp += (_, e) => { e.Handled = true; ClipboardHistoryRequested?.Invoke(this, EventArgs.Empty); };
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
        Clock.FontSize = vertical ? 32 : 38;
        StatsBadge.Visibility = Visibility.Visible;
        Ui.Text(StatsLine, _vertical ? SystemStatsFormat.CompactCapsule(_lastStats) : SystemStatsFormat.DetailedBar(_lastStats));
    }
}
