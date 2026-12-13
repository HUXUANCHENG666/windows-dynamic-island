using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;
using DynamicIsland.Services;
using DynamicIsland.Shell;
using DynamicIsland.Visuals;
using Microsoft.Win32;

namespace DynamicIsland.Views;

/// <summary>
/// 从灵动岛直接展开的完整主题同步设置中心：
/// 覆盖外观停靠、展开卡快捷工具自定义（显隐 + 排位）、完整翻译与接口配置、通知与隐身名单，
/// 并在顶栏常驻「完全关闭」入口，彻底替代系统托盘与独立设置窗。
/// </summary>
public partial class QuickMenuView : UserControl
{
    public event EventHandler? CloseRequested;
    public event EventHandler? ExitRequested;
    public event EventHandler? IdleToolsChanged;

    enum MenuTab { Appearance, Tools, Translate, Privacy }

    static readonly Brush OnDot = Freeze(Color.FromRgb(0x34, 0xD3, 0x99));
    static readonly Brush OffDot = Freeze(Color.FromArgb(0x88, 0xD4, 0xDC, 0xE6));
    static readonly Brush DangerNormal = Freeze(Color.FromArgb(0xB8, 0x99, 0x1B, 0x1B));
    static readonly Brush DangerHover = Freeze(Color.FromArgb(0xD8, 0xB9, 0x1C, 0x1C));
    static readonly Brush DangerPress = Freeze(Color.FromArgb(0xEE, 0xDC, 0x26, 0x26));
    static readonly Brush DangerStroke = Freeze(Color.FromArgb(0xAA, 0xFC, 0xA5, 0xA5));
    static readonly Brush DangerText = Freeze(Color.FromRgb(0xFE, 0xE2, 0xE2));
    static readonly Brush WarnText = Freeze(Color.FromRgb(0xFD, 0xE6, 0x8A));
    static readonly Brush TabBarClassicBg = Freeze(Color.FromArgb(0x24, 0xFF, 0xFF, 0xFF));
    static readonly Brush TabBarGlassBg = Freeze(Color.FromArgb(0x78, 0x0B, 0x11, 0x1B));
    static readonly Brush RowClassicBg = Freeze(Color.FromArgb(0x20, 0xFF, 0xFF, 0xFF));
    static readonly Brush RowGlassBg = Freeze(Color.FromArgb(0x72, 0x0B, 0x11, 0x1B));

    static readonly (string Code, string Label)[] LiveSourceLanguages =
    [
        ("auto", "自动"), ("en", "英语"), ("ja", "日语"), ("ko", "韩语"),
        ("fr", "法语"), ("de", "德语"), ("es", "西语"), ("ru", "俄语"), ("zh", "中文")
    ];

    static readonly (string Code, string Label)[] LiveTargetLanguages =
    [
        ("zh-CN", "简体中文"), ("en", "英语"), ("ja", "日语"), ("ko", "韩语")
    ];

    static readonly (DockAnchor Anchor, string Label)[] DockChoices =
    [
        (DockAnchor.TopLeft, "左上"), (DockAnchor.TopCenter, "顶部"), (DockAnchor.TopRight, "右上"),
        (DockAnchor.LeftCenter, "左侧"), (DockAnchor.RightCenter, "右侧"),
        (DockAnchor.BottomLeft, "左下"), (DockAnchor.BottomCenter, "底部"), (DockAnchor.BottomRight, "右下")
    ];

    readonly FontFamily _font = new(IslandFonts.Ui);
    readonly HoverFill _closeLook = new();
    readonly HoverFill _exitLook = new();
    readonly HoverFill _resetToolsLook = new();
    readonly HoverFill _apiSaveLook = new();
    readonly HoverFill _apiRevertLook = new();
    readonly HoverFill _hideAddLook = new();
    readonly HoverFill _tabAppearanceLook = new();
    readonly HoverFill _tabToolsLook = new();
    readonly HoverFill _tabTranslateLook = new();
    readonly HoverFill _tabPrivacyLook = new();

    ISettingsController? _host;
    SettingsViewModel? _vm;
    IslandSkin _skin = IslandSkin.Default;
    MenuTab _tab = MenuTab.Appearance;
    bool _loading;
    bool _browsingFile;
    bool _vertical;

    public bool IsDialogOpen => _browsingFile;

    public bool IsEditingText =>
        _browsingFile
        || ApiUrlBox.IsKeyboardFocusWithin
        || ApiModelBox.IsKeyboardFocusWithin
        || ApiKeyBox.IsKeyboardFocusWithin
        || ApiRegionBox.IsKeyboardFocusWithin
        || HideNameBox.IsKeyboardFocusWithin;

    public void ClearInputFocus()
    {
        if (IsKeyboardFocusWithin)
            Keyboard.ClearFocus();
    }

    public QuickMenuView()
    {
        InitializeComponent();
        FontFamily = _font;
        TitleText.Foreground = Theme.Title;
        CloseText.Foreground = Theme.Title;
        ExitText.Foreground = DangerText;
        MenuDot.Fill = Theme.Live;

        foreach (var lbl in new[]
        {
            LblSkin, LblPerf, LblIdleStyle, LblEffects, LblMonitors, LblDock,
            LblToolCustom, LblQuickActions,
            LblLiveSource, LblLiveTarget, LblDirection, LblProvider,
            ApiUrlLabel, ApiModelLabel, ApiKeyLabel, ApiRegionLabel,
            LblPrivacyToggles, LblHideAdd, LblHideListed, LblRunningApps
        })
        {
            lbl.Foreground = Theme.Artist;
        }

        ProviderHintText.Foreground = Theme.Artist;
        ApiStatusText.Foreground = WarnText;
        HideStatusText.Foreground = WarnText;
        ResetToolsText.Foreground = Theme.Title;
        ApiSaveText.Foreground = Theme.Title;
        ApiRevertText.Foreground = Theme.Title;
        HideAddText.Foreground = Theme.Title;

        Ui.Hover(CloseButton, _closeLook);
        Ui.Hover(ExitBtn, _exitLook);
        Ui.Hover(ResetToolsBtn, _resetToolsLook);
        Ui.Hover(ApiSaveBtn, _apiSaveLook);
        Ui.Hover(ApiRevertBtn, _apiRevertLook);
        Ui.Hover(HideAddBtn, _hideAddLook);
        Ui.Hover(TabAppearanceBtn, _tabAppearanceLook);
        Ui.Hover(TabToolsBtn, _tabToolsLook);
        Ui.Hover(TabTranslateBtn, _tabTranslateLook);
        Ui.Hover(TabPrivacyBtn, _tabPrivacyLook);

        CloseButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; CloseRequested?.Invoke(this, EventArgs.Empty); };
        ExitBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; ExitRequested?.Invoke(this, EventArgs.Empty); };
        TabAppearanceBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SwitchTab(MenuTab.Appearance); };
        TabToolsBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SwitchTab(MenuTab.Tools); };
        TabTranslateBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SwitchTab(MenuTab.Translate); };
        TabPrivacyBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; SwitchTab(MenuTab.Privacy); };

        ResetToolsBtn.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            if (_host == null) return;
            IdleToolsPolicy.Reset(_host.Settings);
            SettingsStore.Save(_host.Settings);
            IdleToolsChanged?.Invoke(this, EventArgs.Empty);
            RebuildToolsTab();
        };

        ApiSaveBtn.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            if (_vm == null) return;
            if (_vm.TrySaveApi(ApiUrlBox.Text, ApiModelBox.Text, ApiKeyBox.Password, ApiRegionBox.Text))
                SyncApiFields(reload: false);
            else
                SyncApiStatus();
        };
        ApiRevertBtn.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            if (_vm == null) return;
            SyncApiFields(reload: true);
        };
        HideAddBtn.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            AddHideProcess(HideNameBox.Text);
        };

        ApplySkin(IslandSkin.Default);
    }

    internal void Bind(IslandWindow island)
    {
        _host = new IslandSettingsController(island);
        _vm = new SettingsViewModel(_host);
        RefreshAll();
    }

    public void SetVertical(bool vertical)
    {
        if (_vertical == vertical)
            return;
        _vertical = vertical;
        if (_host != null)
            RebuildActiveTab();
    }

    public void ApplySkin(IslandSkin skin)
    {
        _skin = skin;
        bool glass = AppearancePolicy.IsTranslucent(skin);

        TabBarHost.Background = glass ? TabBarGlassBg : TabBarClassicBg;
        TabBarHost.BorderBrush = glass ? Theme.GlassKeyStroke : Theme.Hairline;
        TabBarHost.BorderThickness = new Thickness(1);

        StylePill(CloseButton, _closeLook, glass, active: false);
        StylePill(ResetToolsBtn, _resetToolsLook, glass, active: false);
        StylePill(ApiSaveBtn, _apiSaveLook, glass, active: true);
        StylePill(ApiRevertBtn, _apiRevertLook, glass, active: false);
        StylePill(HideAddBtn, _hideAddLook, glass, active: true);

        _exitLook.Normal = DangerNormal;
        _exitLook.Hover = DangerHover;
        _exitLook.Pressed = DangerPress;
        ExitBtn.BorderBrush = DangerStroke;
        ExitBtn.BorderThickness = new Thickness(1);
        Ui.Paint(ExitBtn, _exitLook);

        UpdateTabStyles(glass);
        if (_host != null)
            RebuildActiveTab();
    }

    public void RefreshAll()
    {
        if (_host == null || _vm == null)
            return;
        _skin = AppearancePolicy.ParseSkin(_host.Settings.IslandSkin);
        bool glass = AppearancePolicy.IsTranslucent(_skin);
        UpdateTabStyles(glass);
        RebuildActiveTab();
    }

    public void TryWheel(int delta)
    {
        if (MenuScroll.ScrollableHeight <= 0)
            return;
        double next = Math.Clamp(MenuScroll.VerticalOffset - delta / 120.0 * 48, 0, MenuScroll.ScrollableHeight);
        MenuScroll.ScrollToVerticalOffset(next);
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(HeaderActions, screenPoint)
            || Hit(TabBarHost, screenPoint)
            || Hit(MenuScroll, screenPoint);
    }

    public bool IsTextInputHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(ApiUrlBox, screenPoint)
            || Hit(ApiModelBox, screenPoint)
            || Hit(ApiKeyBox, screenPoint)
            || Hit(ApiRegionBox, screenPoint)
            || Hit(HideNameBox, screenPoint);
    }

    void SwitchTab(MenuTab tab)
    {
        _tab = tab;
        AppearanceSection.Visibility = tab == MenuTab.Appearance ? Visibility.Visible : Visibility.Collapsed;
        ToolsSection.Visibility = tab == MenuTab.Tools ? Visibility.Visible : Visibility.Collapsed;
        TranslateSection.Visibility = tab == MenuTab.Translate ? Visibility.Visible : Visibility.Collapsed;
        PrivacySection.Visibility = tab == MenuTab.Privacy ? Visibility.Visible : Visibility.Collapsed;
        MenuScroll.ScrollToTop();
        UpdateTabStyles(AppearancePolicy.IsTranslucent(_skin));
        RebuildActiveTab();
    }

    void RebuildActiveTab()
    {
        switch (_tab)
        {
            case MenuTab.Appearance: RebuildAppearanceTab(); break;
            case MenuTab.Tools: RebuildToolsTab(); break;
            case MenuTab.Translate: RebuildTranslateTab(); break;
            case MenuTab.Privacy: RebuildPrivacyTab(); break;
        }
    }

    void UpdateTabStyles(bool glass)
    {
        StyleTab(TabAppearanceBtn, TabAppearanceText, _tabAppearanceLook, glass, _tab == MenuTab.Appearance);
        StyleTab(TabToolsBtn, TabToolsText, _tabToolsLook, glass, _tab == MenuTab.Tools);
        StyleTab(TabTranslateBtn, TabTranslateText, _tabTranslateLook, glass, _tab == MenuTab.Translate);
        StyleTab(TabPrivacyBtn, TabPrivacyText, _tabPrivacyLook, glass, _tab == MenuTab.Privacy);
    }

    void RebuildAppearanceTab()
    {
        if (_host == null) return;
        var s = _host.Settings;
        bool glass = AppearancePolicy.IsTranslucent(_skin);

        SkinWrap.Children.Clear();
        var currentSkin = AppearancePolicy.ParseSkin(s.IslandSkin);
        AddChoiceChip(SkinWrap, "近黑 · 经典", currentSkin == IslandSkin.Default, glass, () => { _host.Skin(IslandSkin.Default); RefreshAll(); });
        AddChoiceChip(SkinWrap, "磨砂毛玻璃", currentSkin == IslandSkin.Acrylic, glass, () => { _host.Skin(IslandSkin.Acrylic); RefreshAll(); });
        AddChoiceChip(SkinWrap, "液态玻璃", currentSkin == IslandSkin.Glass, glass, () => { _host.Skin(IslandSkin.Glass); RefreshAll(); });

        PerfWrap.Children.Clear();
        var perf = AppearancePolicy.ParsePerformance(s.PerformanceMode);
        AddChoiceChip(PerfWrap, "自动（核显节能）", perf == PerformanceProfile.Auto, glass, () => { _host.Performance(PerformanceProfile.Auto); RebuildAppearanceTab(); });
        AddChoiceChip(PerfWrap, "高画质", perf == PerformanceProfile.Quality, glass, () => { _host.Performance(PerformanceProfile.Quality); RebuildAppearanceTab(); });
        AddChoiceChip(PerfWrap, "核显节能", perf == PerformanceProfile.PowerSave, glass, () => { _host.Performance(PerformanceProfile.PowerSave); RebuildAppearanceTab(); });

        IdleStyleWrap.Children.Clear();
        var idle = AppearancePolicy.ParseIdleCapsule(s.IdleCapsuleStyle);
        AddChoiceChip(IdleStyleWrap, "纯胶囊", idle == IdleCapsuleStyle.Minimal, glass, () => { _host.IdleCapsule(IdleCapsuleStyle.Minimal); RebuildAppearanceTab(); });
        AddChoiceChip(IdleStyleWrap, "精简时钟", idle == IdleCapsuleStyle.Clock, glass, () => { _host.IdleCapsule(IdleCapsuleStyle.Clock); RebuildAppearanceTab(); });
        AddChoiceChip(IdleStyleWrap, "系统监控", idle == IdleCapsuleStyle.Stats, glass, () => { _host.IdleCapsule(IdleCapsuleStyle.Stats); RebuildAppearanceTab(); });
        AddChoiceChip(IdleStyleWrap, "时钟 + 监控", idle == IdleCapsuleStyle.ClockAndStats, glass, () => { _host.IdleCapsule(IdleCapsuleStyle.ClockAndStats); RebuildAppearanceTab(); });

        EffectsWrap.Children.Clear();
        AddToggleChip(EffectsWrap, "专辑氛围光", s.ShowAmbientGlow, glass, () => { _host.VisualGlows(!s.ShowAmbientGlow, s.ShowEdgeGlow); RebuildAppearanceTab(); });
        AddToggleChip(EffectsWrap, "边缘呼吸流光", s.ShowEdgeGlow, glass, () => { _host.VisualGlows(s.ShowAmbientGlow, !s.ShowEdgeGlow); RebuildAppearanceTab(); });
        bool startup = false;
        try { startup = StartupRegistration.IsEnabled(); } catch { }
        AddToggleChip(EffectsWrap, "开机启动", startup, glass, () =>
        {
            try { StartupRegistration.SetEnabled(!StartupRegistration.IsEnabled()); }
            catch (Exception ex) { Log.Error("startup", ex); }
            RebuildAppearanceTab();
        });

        MonitorWrap.Children.Clear();
        foreach (var mon in _host.Monitors())
        {
            bool selected = string.IsNullOrEmpty(s.MonitorDeviceName)
                ? mon.Primary
                : string.Equals(s.MonitorDeviceName, mon.DeviceName, StringComparison.OrdinalIgnoreCase);
            string? target = mon.Primary ? null : mon.DeviceName;
            AddChoiceChip(MonitorWrap, mon.Label, selected, glass, () => { _host.Monitor(target); RebuildAppearanceTab(); });
        }

        DockWrap.Children.Clear();
        var currentAnchor = _host.Anchor;
        foreach (var (anchor, label) in DockChoices)
            AddChoiceChip(DockWrap, label, anchor == currentAnchor, glass, () => { _host.Dock(anchor); RebuildAppearanceTab(); });
    }

    void RebuildToolsTab()
    {
        if (_host == null) return;
        bool glass = AppearancePolicy.IsTranslucent(_skin);
        var slots = IdleToolsPolicy.Normalize(_host.Settings);

        ToolOrderList.Children.Clear();
        for (int i = 0; i < slots.Count; i++)
        {
            var slot = slots[i];
            int index = i;
            bool isFirst = index == 0;
            bool isLast = index == slots.Count - 1;

            var row = new Border
            {
                CornerRadius = new CornerRadius(12),
                Padding = new Thickness(10, 6, 8, 6),
                Margin = new Thickness(0, 0, 0, 6),
                Background = glass ? RowGlassBg : RowClassicBg,
                BorderBrush = glass ? Theme.GlassKeyStroke : Theme.Hairline,
                BorderThickness = new Thickness(1)
            };

            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            // 显隐切换胶囊
            var toggleBtn = MakeSmallActionPill(
                slot.Visible ? "显示" : "隐藏",
                slot.Visible,
                glass,
                minWidth: 54,
                () =>
                {
                    IdleToolsPolicy.SetVisible(_host.Settings, slot.Kind, !slot.Visible);
                    SettingsStore.Save(_host.Settings);
                    IdleToolsChanged?.Invoke(this, EventArgs.Empty);
                    RebuildToolsTab();
                },
                withDot: true,
                dotOn: slot.Visible);
            Grid.SetColumn(toggleBtn, 0);

            var labelPanel = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(10, 0, 6, 0) };
            labelPanel.Children.Add(new TextBlock
            {
                Text = $"{index + 1}. {IdleToolsPolicy.LabelOf(slot.Kind)}",
                FontFamily = _font,
                FontSize = 12.5,
                FontWeight = FontWeights.SemiBold,
                Foreground = slot.Visible ? Theme.Title : Theme.Artist,
                TextTrimming = TextTrimming.CharacterEllipsis
            });
            Grid.SetColumn(labelPanel, 1);

            var openBtn = MakeSmallActionPill("打开", false, glass, minWidth: 46, () => LaunchTool(slot.Kind));
            openBtn.Margin = new Thickness(0, 0, 4, 0);
            Grid.SetColumn(openBtn, 2);

            var upBtn = MakeOrderArrow("↑", !isFirst, glass, () => MoveTool(slot.Kind, -1));
            upBtn.Margin = new Thickness(0, 0, 4, 0);
            Grid.SetColumn(upBtn, 3);

            var downBtn = MakeOrderArrow("↓", !isLast, glass, () => MoveTool(slot.Kind, +1));
            Grid.SetColumn(downBtn, 4);

            grid.Children.Add(toggleBtn);
            grid.Children.Add(labelPanel);
            grid.Children.Add(openBtn);
            grid.Children.Add(upBtn);
            grid.Children.Add(downBtn);
            row.Child = grid;
            ToolOrderList.Children.Add(row);
        }

        QuickActionsWrap.Children.Clear();
        AddActionChip(QuickActionsWrap, "翻译剪贴板", true, glass, () => { CloseRequested?.Invoke(this, EventArgs.Empty); _host.Tool("clipboard"); });
        AddActionChip(QuickActionsWrap, "上次翻译", _host.HasTranslation, glass, () => { CloseRequested?.Invoke(this, EventArgs.Empty); _host.Tool("recall"); });
        AddActionChip(QuickActionsWrap, "打开诊断日志", true, glass, () => _host.Tool("log"));
    }

    void MoveTool(IdleToolKind kind, int delta)
    {
        if (_host == null) return;
        IdleToolsPolicy.Move(_host.Settings, kind, delta);
        SettingsStore.Save(_host.Settings);
        IdleToolsChanged?.Invoke(this, EventArgs.Empty);
        RebuildToolsTab();
    }

    void LaunchTool(IdleToolKind kind)
    {
        if (_host == null) return;
        string action = kind switch
        {
            IdleToolKind.Stopwatch => "stopwatch",
            IdleToolKind.Focus => "focus",
            IdleToolKind.Camera => "camera",
            IdleToolKind.LiveTranslate => "live",
            IdleToolKind.Shelf => "shelf",
            IdleToolKind.Clipboard => "history",
            _ => "stopwatch"
        };
        CloseRequested?.Invoke(this, EventArgs.Empty);
        _host.Tool(action);
    }

    void RebuildTranslateTab()
    {
        if (_host == null || _vm == null) return;
        var s = _host.Settings;
        bool glass = AppearancePolicy.IsTranslucent(_skin);

        LiveToggleWrap.Children.Clear();
        AddToggleChip(LiveToggleWrap, _host.LiveOpen ? "实时翻译（运行中）" : "开启实时翻译", _host.LiveOpen, glass, () =>
        {
            CloseRequested?.Invoke(this, EventArgs.Empty);
            _host.Live();
        });

        LiveSourceWrap.Children.Clear();
        foreach (var (code, label) in LiveSourceLanguages)
        {
            bool selected = string.Equals(s.LiveSourceLanguage, code, StringComparison.OrdinalIgnoreCase);
            AddChoiceChip(LiveSourceWrap, label, selected, glass, () =>
            {
                _host.LiveLanguages(code, s.LiveTargetLanguage);
                RebuildTranslateTab();
            });
        }

        LiveTargetWrap.Children.Clear();
        foreach (var (code, label) in LiveTargetLanguages)
        {
            bool selected = string.Equals(s.LiveTargetLanguage, code, StringComparison.OrdinalIgnoreCase);
            AddChoiceChip(LiveTargetWrap, label, selected, glass, () =>
            {
                _host.LiveLanguages(s.LiveSourceLanguage, code);
                RebuildTranslateTab();
            });
        }

        DirectionWrap.Children.Clear();
        var dir = TranslatePolicy.Parse(s.TranslateDirection);
        AddChoiceChip(DirectionWrap, "自动", dir == TranslateDirection.Auto, glass, () => { _host.Direction(TranslateDirection.Auto); RebuildTranslateTab(); });
        AddChoiceChip(DirectionWrap, "中 → 英", dir == TranslateDirection.ChineseToEnglish, glass, () => { _host.Direction(TranslateDirection.ChineseToEnglish); RebuildTranslateTab(); });
        AddChoiceChip(DirectionWrap, "英 → 中", dir == TranslateDirection.EnglishToChinese, glass, () => { _host.Direction(TranslateDirection.EnglishToChinese); RebuildTranslateTab(); });
        AddChoiceChip(DirectionWrap, "日 → 中", dir == TranslateDirection.JapaneseToChinese, glass, () => { _host.Direction(TranslateDirection.JapaneseToChinese); RebuildTranslateTab(); });

        if (!_vm.IsApiDirty)
            _vm.ReloadApi();

        ProviderWrap.Children.Clear();
        foreach (var (kind, label) in new[]
        {
            (TranslateApiKind.Default, "MyMemory"),
            (TranslateApiKind.Custom, "OpenAI"),
            (TranslateApiKind.Libre, "Libre"),
            (TranslateApiKind.Azure, "Azure"),
            (TranslateApiKind.DeepL, "DeepL")
        })
        {
            AddChoiceChip(ProviderWrap, label, _vm.DraftKind == kind, glass, () =>
            {
                _vm.SwitchProvider(kind, ApiUrlBox.Text, ApiModelBox.Text, ApiKeyBox.Password, ApiRegionBox.Text);
                RebuildTranslateTab();
            });
        }

        SyncApiFields(reload: false);
    }

    void SyncApiFields(bool reload)
    {
        if (_vm == null) return;
        _loading = true;
        try
        {
            if (reload)
                _vm.ReloadApi();
            var api = _vm.CurrentDraft;
            var kind = _vm.DraftKind;
            ApiUrlBox.Text = api.BaseUrl ?? "";
            ApiModelBox.Text = api.Model ?? "";
            ApiKeyBox.Password = api.ApiKey ?? "";
            ApiRegionBox.Text = api.Region ?? "";
            ProviderHintText.Text = _vm.ProviderHint;
            ApiFieldsPanel.Visibility = kind == TranslateApiKind.Default ? Visibility.Collapsed : Visibility.Visible;
            ApiUrlBox.Visibility = ApiUrlLabel.Visibility = kind is TranslateApiKind.Custom or TranslateApiKind.Libre ? Visibility.Visible : Visibility.Collapsed;
            ApiModelBox.Visibility = ApiModelLabel.Visibility = kind == TranslateApiKind.Custom ? Visibility.Visible : Visibility.Collapsed;
            ApiRegionBox.Visibility = ApiRegionLabel.Visibility = kind == TranslateApiKind.Azure ? Visibility.Visible : Visibility.Collapsed;
            ApiKeyLabel.Text = kind == TranslateApiKind.Libre ? "API 密钥（实例未启用密钥时可留空）" : "API 密钥";
            SyncApiStatus();
        }
        finally { _loading = false; }
    }

    void SyncApiStatus()
    {
        if (_vm == null) return;
        ApiStatusText.Text = _vm.ApiStatus;
        ApiSaveBtn.Opacity = _vm.IsApiDirty ? 1 : 0.45;
        ApiSaveBtn.IsHitTestVisible = _vm.IsApiDirty;
        ApiRevertBtn.Opacity = _vm.IsApiDirty ? 1 : 0.45;
        ApiRevertBtn.IsHitTestVisible = _vm.IsApiDirty;
    }

    void ApiField_Changed(object sender, TextChangedEventArgs e)
    {
        if (_loading || _vm == null) return;
        _vm.MarkApiDirty();
        SyncApiStatus();
    }

    void ApiKey_Changed(object sender, RoutedEventArgs e)
    {
        if (_loading || _vm == null) return;
        _vm.MarkApiDirty();
        SyncApiStatus();
    }

    void RebuildPrivacyTab()
    {
        if (_host == null || _vm == null) return;
        var s = _host.Settings;
        bool glass = AppearancePolicy.IsTranslucent(_skin);

        PrivacyTogglesWrap.Children.Clear();
        AddToggleChip(PrivacyTogglesWrap, "系统通知送达灵动岛", s.NotificationCenter, glass, () =>
        {
            _host.Notifications();
            RebuildPrivacyTab();
        });
        AddToggleChip(PrivacyTogglesWrap, "临时隐身（收成边缘小点）", s.Stealth, glass, () =>
        {
            _host.Stealth();
            RebuildPrivacyTab();
        });

        HideToolsWrap.Children.Clear();
        AddActionChip(HideToolsWrap, "选择程序…", true, glass, BrowseHideProgram);
        var suggested = HidePolicy.NormalizeProcess(_host.SuggestedProcess);
        bool hasSuggested = HideListEditor.CanList(suggested);
        AddActionChip(HideToolsWrap, hasSuggested ? $"添加 {suggested}" : "无先前应用", hasSuggested, glass, () =>
        {
            if (hasSuggested) AddHideProcess(suggested);
        });
        AddActionChip(HideToolsWrap, "刷新列表", true, glass, RebuildPrivacyTab);

        HideStatusText.Text = _vm.HideStatus;

        HideListedWrap.Children.Clear();
        var listed = _vm.GetHideList();
        if (listed.Count == 0)
        {
            HideListedWrap.Children.Add(new TextBlock { Text = "尚未添加隐身应用", FontSize = 11.5, Foreground = Theme.Quiet, Margin = new Thickness(2, 0, 0, 2) });
        }
        else
        {
            foreach (var proc in listed)
            {
                var normalized = HidePolicy.NormalizeProcess(proc);
                AddActionChip(HideListedWrap, $"{normalized}  ×", true, glass, () =>
                {
                    if (_vm.TryRemoveHideProcess(normalized))
                        RebuildPrivacyTab();
                });
            }
        }

        RunningAppsWrap.Children.Clear();
        if (_vm.TryGetRunningCandidates(out var candidates))
        {
            if (candidates.Count == 0)
            {
                RunningAppsWrap.Children.Add(new TextBlock { Text = "暂无可添加的运行窗口", FontSize = 11.5, Foreground = Theme.Quiet, Margin = new Thickness(2, 0, 0, 2) });
            }
            else
            {
                foreach (var proc in candidates)
                    AddActionChip(RunningAppsWrap, proc, true, glass, () => AddHideProcess(proc));
            }
        }
        else
        {
            HideStatusText.Text = _vm.HideStatus;
        }
    }

    void AddHideProcess(string raw)
    {
        if (_vm == null) return;
        if (_vm.TryAddHideProcess(raw))
            HideNameBox.Text = "";
        RebuildPrivacyTab();
    }

    void BrowseHideProgram()
    {
        _browsingFile = true;
        try
        {
            var dialog = new OpenFileDialog { Title = "选择要自动隐藏灵动岛的程序", Filter = "应用程序 (*.exe)|*.exe" };
            if (dialog.ShowDialog() == true)
                AddHideProcess(dialog.FileName);
        }
        finally
        {
            _browsingFile = false;
        }
    }

    void HideNameBox_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Enter) return;
        e.Handled = true;
        AddHideProcess(HideNameBox.Text);
    }

    void AddChoiceChip(WrapPanel host, string text, bool selected, bool glass, Action onClick)
    {
        var border = new Border
        {
            MinHeight = 34,
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(12, 6, 12, 6),
            Margin = new Thickness(0, 0, 6, 6),
            Child = new TextBlock
            {
                Text = text,
                FontFamily = _font,
                FontSize = 12,
                FontWeight = selected ? FontWeights.SemiBold : FontWeights.Normal,
                Foreground = selected && !glass ? Theme.Ink : Theme.Title,
                VerticalAlignment = VerticalAlignment.Center
            }
        };
        var fill = new HoverFill();
        Ui.Hover(border, fill);
        StylePill(border, fill, glass, active: selected);
        border.MouseLeftButtonUp += (_, e) => { e.Handled = true; onClick(); };
        host.Children.Add(border);
    }

    void AddToggleChip(WrapPanel host, string text, bool on, bool glass, Action onClick)
    {
        var border = MakeSmallActionPill(text, on, glass, minWidth: 0, onClick, withDot: true, dotOn: on);
        border.MinHeight = 36;
        border.Padding = new Thickness(12, 6, 12, 6);
        border.Margin = new Thickness(0, 0, 6, 6);
        host.Children.Add(border);
    }

    void AddActionChip(WrapPanel host, string text, bool enabled, bool glass, Action onClick)
    {
        var border = new Border
        {
            MinHeight = 34,
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(12, 6, 12, 6),
            Margin = new Thickness(0, 0, 6, 6),
            Opacity = enabled ? 1 : 0.4,
            IsHitTestVisible = enabled,
            Child = new TextBlock
            {
                Text = text,
                FontFamily = _font,
                FontSize = 12,
                Foreground = Theme.Title,
                VerticalAlignment = VerticalAlignment.Center,
                TextTrimming = TextTrimming.CharacterEllipsis,
                MaxWidth = 220
            }
        };
        var fill = new HoverFill();
        Ui.Hover(border, fill);
        StylePill(border, fill, glass, active: false);
        border.MouseLeftButtonUp += (_, e) => { e.Handled = true; onClick(); };
        host.Children.Add(border);
    }

    Border MakeSmallActionPill(string text, bool active, bool glass, double minWidth, Action onClick, bool withDot = false, bool dotOn = false)
    {
        UIElement content;
        var label = new TextBlock
        {
            Text = text,
            FontFamily = _font,
            FontSize = 11.5,
            FontWeight = active ? FontWeights.SemiBold : FontWeights.Normal,
            Foreground = active && !glass ? Theme.Ink : Theme.Title,
            VerticalAlignment = VerticalAlignment.Center
        };
        if (withDot)
        {
            var stack = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            stack.Children.Add(new System.Windows.Shapes.Ellipse
            {
                Width = 7,
                Height = 7,
                Fill = dotOn ? OnDot : OffDot,
                Margin = new Thickness(0, 0, 6, 0),
                VerticalAlignment = VerticalAlignment.Center
            });
            stack.Children.Add(label);
            content = stack;
        }
        else
        {
            content = label;
        }

        var border = new Border
        {
            MinWidth = minWidth,
            MinHeight = 32,
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(10, 4, 10, 4),
            Child = content
        };
        var fill = new HoverFill();
        Ui.Hover(border, fill);
        StylePill(border, fill, glass, active: active);
        border.MouseLeftButtonUp += (_, e) => { e.Handled = true; onClick(); };
        return border;
    }

    Border MakeOrderArrow(string glyph, bool enabled, bool glass, Action onClick)
    {
        var border = new Border
        {
            Width = 32,
            Height = 32,
            CornerRadius = new CornerRadius(10),
            Opacity = enabled ? 1 : 0.3,
            IsHitTestVisible = enabled,
            Child = new TextBlock
            {
                Text = glyph,
                FontFamily = _font,
                FontSize = 13,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.Title,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center
            }
        };
        var fill = new HoverFill();
        Ui.Hover(border, fill);
        StylePill(border, fill, glass, active: false);
        border.MouseLeftButtonUp += (_, e) => { e.Handled = true; onClick(); };
        return border;
    }

    static void StyleTab(Border border, TextBlock label, HoverFill fill, bool glass, bool selected)
    {
        if (selected)
        {
            if (glass)
            {
                fill.Normal = Theme.GlassActive;
                fill.Hover = Theme.GlassActiveHover;
                fill.Pressed = Theme.GlassKeyPress;
                border.BorderBrush = Theme.GlassActiveStroke;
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
            label.Foreground = Theme.Title;
        }
        Ui.Paint(border, fill);
    }

    static void StylePill(Border border, HoverFill fill, bool glass, bool active)
    {
        if (glass)
        {
            fill.Normal = active ? Theme.GlassActive : Theme.GlassKey;
            fill.Hover = active ? Theme.GlassActiveHover : Theme.GlassKeyHover;
            fill.Pressed = Theme.GlassKeyPress;
            border.BorderBrush = active ? Theme.GlassActiveStroke : Theme.GlassKeyStroke;
            border.BorderThickness = new Thickness(1);
        }
        else if (active)
        {
            fill.Normal = Theme.Title;
            fill.Hover = Theme.Title;
            fill.Pressed = Theme.ChipHover;
            border.BorderBrush = Brushes.Transparent;
            border.BorderThickness = new Thickness(0);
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

    static SolidColorBrush Freeze(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }
}
