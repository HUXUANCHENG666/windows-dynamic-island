using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using DynamicIsland.Core.Island;
using DynamicIsland.Services;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

/// <summary>
/// 从灵动岛直接展开的快捷菜单，完整复用当前岛体皮肤（经典黑 / 磨砂毛玻璃 / 液态玻璃）
/// 与触屏友好大尺寸按钮，替代原有的任务栏悬浮小菜单。
/// </summary>
public partial class QuickMenuView : UserControl
{
    public event EventHandler? CloseRequested;
    public event EventHandler<IslandSkin>? SkinSelected;
    public event EventHandler? StealthToggled;
    public event EventHandler? StartupToggled;
    public event EventHandler? ShelfRequested;
    public event EventHandler? ClipboardRequested;
    public event EventHandler<string?>? MonitorSelected;
    public event EventHandler? SettingsRequested;
    public event EventHandler? ExitRequested;

    static readonly Brush OnDot = Freeze(Color.FromRgb(0x34, 0xD3, 0x99));
    static readonly Brush OffDot = Freeze(Color.FromArgb(0x66, 0xFF, 0xFF, 0xFF));
    static readonly Brush ShelfAccent = Freeze(Color.FromRgb(0x63, 0xD2, 0xFF));
    static readonly Brush ClipAccent = Freeze(Color.FromRgb(0xA7, 0x8B, 0xFA));
    static readonly Brush DangerNormal = Freeze(Color.FromArgb(0x30, 0xEF, 0x44, 0x44));
    static readonly Brush DangerHover = Freeze(Color.FromArgb(0x4C, 0xEF, 0x44, 0x44));
    static readonly Brush DangerPress = Freeze(Color.FromArgb(0x66, 0xEF, 0x44, 0x44));
    static readonly Brush DangerText = Freeze(Color.FromRgb(0xFC, 0xA5, 0xA5));
    static readonly Brush SegmentClassicBg = Freeze(Color.FromArgb(0x18, 0xFF, 0xFF, 0xFF));
    static readonly Brush SegmentGlassBg = Freeze(Color.FromArgb(0x22, 0xF4, 0xFB, 0xFF));
    static readonly Brush GlassActiveFill = Freeze(Color.FromArgb(0x6A, 0xF4, 0xFB, 0xFF));
    static readonly Brush GlassActiveHover = Freeze(Color.FromArgb(0x82, 0xF4, 0xFB, 0xFF));

    readonly HoverFill _closeLook = new();
    readonly HoverFill _stealthLook = new();
    readonly HoverFill _startupLook = new();
    readonly HoverFill _shelfLook = new();
    readonly HoverFill _clipLook = new();
    readonly HoverFill _settingsLook = new();
    readonly HoverFill _exitLook = new();
    readonly HoverFill _skinDefaultLook = new();
    readonly HoverFill _skinAcrylicLook = new();
    readonly HoverFill _skinGlassLook = new();

    IslandSkin _skin = IslandSkin.Default;
    bool _stealth;
    bool _startup;
    bool _vertical;

    public QuickMenuView()
    {
        InitializeComponent();
        var font = new FontFamily(IslandFonts.Ui);
        TitleText.FontFamily = font;
        CloseText.FontFamily = font;
        SkinDefaultText.FontFamily = font;
        SkinAcrylicText.FontFamily = font;
        SkinGlassText.FontFamily = font;
        StealthLabel.FontFamily = font;
        StealthState.FontFamily = font;
        StartupLabel.FontFamily = font;
        StartupState.FontFamily = font;
        ShelfLabel.FontFamily = font;
        ShelfState.FontFamily = font;
        ClipboardLabel.FontFamily = font;
        ClipboardState.FontFamily = font;
        MonitorHeader.FontFamily = font;
        SettingsText.FontFamily = font;
        ExitText.FontFamily = font;

        TitleText.Foreground = Theme.Title;
        CloseText.Foreground = Theme.Title;
        StealthLabel.Foreground = Theme.Title;
        StealthState.Foreground = Theme.Artist;
        StartupLabel.Foreground = Theme.Title;
        StartupState.Foreground = Theme.Artist;
        ShelfLabel.Foreground = Theme.Title;
        ShelfState.Foreground = Theme.Artist;
        ClipboardLabel.Foreground = Theme.Title;
        ClipboardState.Foreground = Theme.Artist;
        MonitorHeader.Foreground = Theme.Quiet;
        ExitText.Foreground = DangerText;

        MenuDot.Fill = Theme.Live;
        ShelfDot.Fill = ShelfAccent;
        ClipboardDot.Fill = ClipAccent;

        Ui.Hover(CloseButton, _closeLook);
        Ui.Hover(StealthTile, _stealthLook);
        Ui.Hover(StartupTile, _startupLook);
        Ui.Hover(ShelfTile, _shelfLook);
        Ui.Hover(ClipboardTile, _clipLook);
        Ui.Hover(SettingsBtn, _settingsLook);
        Ui.Hover(ExitBtn, _exitLook);
        Ui.Hover(SkinDefaultBtn, _skinDefaultLook);
        Ui.Hover(SkinAcrylicBtn, _skinAcrylicLook);
        Ui.Hover(SkinGlassBtn, _skinGlassLook);

        CloseButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; CloseRequested?.Invoke(this, EventArgs.Empty); };
        SkinDefaultBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SkinSelected?.Invoke(this, IslandSkin.Default); };
        SkinAcrylicBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SkinSelected?.Invoke(this, IslandSkin.Acrylic); };
        SkinGlassBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SkinSelected?.Invoke(this, IslandSkin.Glass); };
        StealthTile.MouseLeftButtonUp += (_, e) => { e.Handled = true; StealthToggled?.Invoke(this, EventArgs.Empty); };
        StartupTile.MouseLeftButtonUp += (_, e) => { e.Handled = true; StartupToggled?.Invoke(this, EventArgs.Empty); };
        ShelfTile.MouseLeftButtonUp += (_, e) => { e.Handled = true; ShelfRequested?.Invoke(this, EventArgs.Empty); };
        ClipboardTile.MouseLeftButtonUp += (_, e) => { e.Handled = true; ClipboardRequested?.Invoke(this, EventArgs.Empty); };
        SettingsBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SettingsRequested?.Invoke(this, EventArgs.Empty); };
        ExitBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; ExitRequested?.Invoke(this, EventArgs.Empty); };

        ApplySkin(IslandSkin.Default);
    }

    public void SetVertical(bool vertical)
    {
        if (_vertical == vertical)
            return;
        _vertical = vertical;
        TileGrid.Columns = vertical ? 1 : 2;
        var tileMargin = vertical ? new Thickness(0, 0, 0, 7) : new Thickness(0, 0, 4, 8);
        var rightTileMargin = vertical ? new Thickness(0, 0, 0, 7) : new Thickness(4, 0, 0, 8);
        StealthTile.Margin = tileMargin;
        StartupTile.Margin = rightTileMargin;
        ShelfTile.Margin = vertical ? new Thickness(0, 0, 0, 7) : new Thickness(0, 0, 4, 0);
        ClipboardTile.Margin = vertical ? new Thickness(0) : new Thickness(4, 0, 0, 0);
    }

    public void ApplySkin(IslandSkin skin)
    {
        _skin = skin;
        bool glass = AppearancePolicy.IsTranslucent(skin);
        SkinSegmentHost.Background = glass ? SegmentGlassBg : SegmentClassicBg;
        SkinSegmentHost.BorderBrush = glass ? Theme.GlassKeyStroke : Theme.Hairline;
        SkinSegmentHost.BorderThickness = new Thickness(1);

        StyleSurface(CloseButton, _closeLook, glass, active: false);
        StyleSurface(StealthTile, _stealthLook, glass, active: _stealth);
        StyleSurface(StartupTile, _startupLook, glass, active: _startup);
        StyleSurface(ShelfTile, _shelfLook, glass, active: false);
        StyleSurface(ClipboardTile, _clipLook, glass, active: false);

        StyleSegment(SkinDefaultBtn, SkinDefaultText, _skinDefaultLook, glass, selected: skin == IslandSkin.Default);
        StyleSegment(SkinAcrylicBtn, SkinAcrylicText, _skinAcrylicLook, glass, selected: skin == IslandSkin.Acrylic);
        StyleSegment(SkinGlassBtn, SkinGlassText, _skinGlassLook, glass, selected: skin == IslandSkin.Glass);

        if (glass)
        {
            _settingsLook.Normal = GlassActiveFill;
            _settingsLook.Hover = GlassActiveHover;
            _settingsLook.Pressed = Theme.GlassKeyPress;
            SettingsBtn.BorderBrush = Theme.GlassKeyStroke;
            SettingsBtn.BorderThickness = new Thickness(1);
            SettingsText.Foreground = Theme.Title;
        }
        else
        {
            _settingsLook.Normal = Theme.Title;
            _settingsLook.Hover = Theme.Title;
            _settingsLook.Pressed = Theme.ChipHover;
            SettingsBtn.BorderBrush = Brushes.Transparent;
            SettingsBtn.BorderThickness = new Thickness(0);
            SettingsText.Foreground = Theme.Ink;
        }
        Ui.Paint(SettingsBtn, _settingsLook);

        _exitLook.Normal = DangerNormal;
        _exitLook.Hover = DangerHover;
        _exitLook.Pressed = DangerPress;
        ExitBtn.BorderBrush = glass ? DangerHover : Brushes.Transparent;
        ExitBtn.BorderThickness = glass ? new Thickness(1) : new Thickness(0);
        Ui.Paint(ExitBtn, _exitLook);
    }

    internal void RefreshState(
        IslandSkin skin,
        bool stealth,
        bool startup,
        int shelfCount,
        int clipboardCount,
        IReadOnlyList<MonitorDesc> monitors,
        string? selectedMonitorDevice)
    {
        _stealth = stealth;
        _startup = startup;

        StealthDot.Fill = stealth ? OnDot : OffDot;
        Ui.Text(StealthState, stealth ? "已开启" : "已关闭");
        StartupDot.Fill = startup ? OnDot : OffDot;
        Ui.Text(StartupState, startup ? "已开启" : "已关闭");
        Ui.Text(ShelfState, shelfCount > 0 ? $"已暂存 {shelfCount} 项" : "拖入暂存");
        Ui.Text(ClipboardState, clipboardCount > 0 ? $"已有 {clipboardCount} 条" : "暂无记录");

        ApplySkin(skin);
        RenderMonitors(monitors, selectedMonitorDevice, AppearancePolicy.IsTranslucent(skin));
    }

    public void TryWheel(int delta)
    {
        if (MenuScroll.ScrollableHeight <= 0)
            return;
        double next = Math.Clamp(MenuScroll.VerticalOffset - delta / 120.0 * 44, 0, MenuScroll.ScrollableHeight);
        MenuScroll.ScrollToVerticalOffset(next);
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(CloseButton, screenPoint)
            || Hit(SkinSegmentHost, screenPoint)
            || Hit(TileGrid, screenPoint)
            || Hit(MonitorSection, screenPoint)
            || Hit(SettingsBtn, screenPoint)
            || Hit(ExitBtn, screenPoint);
    }

    void RenderMonitors(IReadOnlyList<MonitorDesc> monitors, string? selectedDevice, bool glass)
    {
        MonitorList.Children.Clear();
        if (monitors.Count <= 1)
        {
            MonitorSection.Visibility = Visibility.Collapsed;
            return;
        }

        MonitorSection.Visibility = Visibility.Visible;
        var font = TitleText.FontFamily;
        foreach (var mon in monitors)
        {
            bool selected = selectedDevice == null
                ? mon.IsPrimary
                : string.Equals(mon.DeviceName, selectedDevice, StringComparison.OrdinalIgnoreCase);
            string? targetDevice = mon.IsPrimary ? null : mon.DeviceName;

            var chip = new Border
            {
                MinHeight = 36,
                CornerRadius = new CornerRadius(12),
                Padding = new Thickness(11, 6, 11, 6),
                Margin = new Thickness(0, 0, 6, 6)
            };
            var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(new System.Windows.Shapes.Ellipse
            {
                Width = 6,
                Height = 6,
                Fill = selected ? OnDot : OffDot,
                Margin = new Thickness(0, 0, 6, 0),
                VerticalAlignment = VerticalAlignment.Center
            });
            row.Children.Add(new TextBlock
            {
                Text = mon.Label,
                FontFamily = font,
                FontSize = 11.5,
                FontWeight = selected ? FontWeights.SemiBold : FontWeights.Normal,
                Foreground = Theme.Title,
                VerticalAlignment = VerticalAlignment.Center
            });
            chip.Child = row;
            var fill = new HoverFill();
            Ui.Hover(chip, fill);
            StyleSurface(chip, fill, glass, active: selected);
            chip.MouseLeftButtonUp += (_, e) =>
            {
                e.Handled = true;
                MonitorSelected?.Invoke(this, targetDevice);
            };
            MonitorList.Children.Add(chip);
        }
    }

    static void StyleSegment(Border border, TextBlock label, HoverFill fill, bool glass, bool selected)
    {
        if (selected)
        {
            if (glass)
            {
                fill.Normal = GlassActiveFill;
                fill.Hover = GlassActiveHover;
                fill.Pressed = Theme.GlassKeyPress;
                border.BorderBrush = Theme.GlassKeyStroke;
                border.BorderThickness = new Thickness(1);
                label.Foreground = Theme.Title;
            }
            else
            {
                fill.Normal = Theme.Title;
                fill.Hover = Theme.Title;
                fill.Pressed = Theme.ChipHover;
                border.BorderBrush = Brushes.Transparent;
                border.BorderThickness = new Thickness(0);
                label.Foreground = Theme.Ink;
            }
        }
        else
        {
            fill.Normal = Brushes.Transparent;
            fill.Hover = glass ? Theme.GlassKey : Theme.Hover;
            fill.Pressed = glass ? Theme.GlassKeyHover : Theme.Chip;
            border.BorderBrush = Brushes.Transparent;
            border.BorderThickness = new Thickness(0);
            label.Foreground = Theme.Artist;
        }
        Ui.Paint(border, fill);
    }

    static void StyleSurface(Border border, HoverFill fill, bool glass, bool active)
    {
        if (glass)
        {
            fill.Normal = active ? GlassActiveFill : Theme.GlassKey;
            fill.Hover = active ? GlassActiveHover : Theme.GlassKeyHover;
            fill.Pressed = Theme.GlassKeyPress;
            border.BorderBrush = Theme.GlassKeyStroke;
            border.BorderThickness = new Thickness(1);
        }
        else
        {
            fill.Normal = active ? Theme.ChipHover : Theme.Chip;
            fill.Hover = Theme.ChipHover;
            fill.Pressed = Theme.Hover;
            border.BorderBrush = active ? Theme.Hairline : Brushes.Transparent;
            border.BorderThickness = active ? new Thickness(1) : new Thickness(0);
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

    static SolidColorBrush Freeze(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }
}
