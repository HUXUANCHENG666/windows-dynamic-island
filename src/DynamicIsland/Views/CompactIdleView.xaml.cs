using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.SystemState;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class CompactIdleView : UserControl
{
    static readonly CultureInfo Chinese = CultureInfo.GetCultureInfo("zh-CN");
    static readonly Brush LowLoad = Freeze(Color.FromRgb(0x34, 0xD3, 0x99));
    static readonly Brush MidLoad = Freeze(Color.FromRgb(0x38, 0xBD, 0xF8));
    static readonly Brush HighLoad = Freeze(Color.FromRgb(0xFB, 0x92, 0x3C));

    IdleCapsuleStyle _style = IdleCapsuleStyle.Clock;
    bool _vertical;

    public CompactIdleView()
    {
        InitializeComponent();
        var font = new FontFamily(IslandFonts.Ui);
        ClockText.FontFamily = font;
        StatsText.FontFamily = font;
        ClockText.Foreground = Theme.Title;
        StatsText.Foreground = Theme.Artist;
        LoadDot.Fill = LowLoad;
        ApplyLayout();
    }

    public void SetStyle(IdleCapsuleStyle style)
    {
        if (_style == style)
            return;
        _style = style;
        ApplyLayout();
    }

    public void SetVertical(bool vertical)
    {
        if (_vertical == vertical)
            return;
        _vertical = vertical;
        ApplyLayout();
    }

    public void Update(DateTime now, SystemSnapshot stats)
    {
        if (_style == IdleCapsuleStyle.Minimal)
            return;
        if (_vertical)
        {
            Ui.Text(ClockText, now.ToString("HH\nmm", Chinese));
            Ui.Text(StatsText, $"{stats.CpuPercent}%");
        }
        else
        {
            Ui.Text(ClockText, now.ToString("HH:mm", Chinese));
            Ui.Text(StatsText, SystemStatsFormat.CompactCapsule(stats));
        }

        LoadDot.Fill = stats.CpuPercent >= 75 ? HighLoad : stats.CpuPercent >= 40 ? MidLoad : LowLoad;
    }

    void ApplyLayout()
    {
        if (_style == IdleCapsuleStyle.Minimal)
        {
            Root.Visibility = Visibility.Collapsed;
            return;
        }

        Root.Visibility = Visibility.Visible;
        if (_vertical)
        {
            Root.Margin = new Thickness(2, 10, 2, 10);
            ClockText.Visibility = _style is IdleCapsuleStyle.Clock or IdleCapsuleStyle.ClockAndStats ? Visibility.Visible : Visibility.Collapsed;
            StatsPanel.Visibility = _style == IdleCapsuleStyle.Stats ? Visibility.Visible : Visibility.Collapsed;
            Grid.SetColumn(ClockText, 0);
            Grid.SetColumnSpan(ClockText, 3);
            Grid.SetColumn(StatsPanel, 0);
            Grid.SetColumnSpan(StatsPanel, 3);
            ClockText.TextAlignment = TextAlignment.Center;
            LoadDot.Visibility = Visibility.Collapsed;
            return;
        }

        Root.Margin = new Thickness(14, 0, 14, 0);
        LoadDot.Visibility = Visibility.Visible;
        switch (_style)
        {
            case IdleCapsuleStyle.Clock:
                ClockText.Visibility = Visibility.Visible;
                StatsPanel.Visibility = Visibility.Collapsed;
                Grid.SetColumn(ClockText, 0);
                Grid.SetColumnSpan(ClockText, 3);
                break;
            case IdleCapsuleStyle.Stats:
                ClockText.Visibility = Visibility.Collapsed;
                StatsPanel.Visibility = Visibility.Visible;
                Grid.SetColumn(StatsPanel, 0);
                Grid.SetColumnSpan(StatsPanel, 3);
                break;
            case IdleCapsuleStyle.ClockAndStats:
                ClockText.Visibility = Visibility.Visible;
                StatsPanel.Visibility = Visibility.Visible;
                Grid.SetColumn(ClockText, 0);
                Grid.SetColumnSpan(ClockText, 1);
                Grid.SetColumn(StatsPanel, 2);
                Grid.SetColumnSpan(StatsPanel, 1);
                break;
        }
    }

    static SolidColorBrush Freeze(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }
}
