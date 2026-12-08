using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;
using DynamicIsland.Native;
using DynamicIsland.Services;

namespace DynamicIsland.Shell;

public partial class SettingsWindow : Window
{
    readonly SettingsViewModel _vm;
    readonly ISettingsController _host;
    bool _loading = true;
    bool _allowClose;

    public SettingsWindow(IslandWindow island) : this(new IslandSettingsController(island)) { }

    // CI 使用纯内存控制器加载同一份 BAML，不启动岛、网络、音频、摄像头或设置文件写入。
    internal SettingsWindow(ISettingsController host)
    {
        _host = host;
        _vm = new SettingsViewModel(host);
        DataContext = _vm;
        InitializeComponent();
        BuildPlacement();
        RefreshFromIsland();
        Navigation.SelectedIndex = 0;
        SourceInitialized += (_, _) =>
        {
            var handle = new WindowInteropHelper(this).Handle;
            long style = NativeMethods.GetWindowLongPtr(handle, NativeMethods.GWL_EXSTYLE).ToInt64();
            NativeMethods.SetWindowLongPtr(handle, NativeMethods.GWL_EXSTYLE,
                new IntPtr((style | NativeMethods.WS_EX_TOOLWINDOW) & ~NativeMethods.WS_EX_APPWINDOW));
            FitToWorkArea();
        };
        DpiChanged += (_, _) => FitToWorkArea();
        Activated += (_, _) => RefreshFromIsland();
        Closing += OnClosing;
    }

    void FitToWorkArea()
    {
        var work = SystemParameters.WorkArea;
        double width = work.Width, height = work.Height;
        var handle = new WindowInteropHelper(this).Handle;
        if (handle != IntPtr.Zero && NativeMethods.GetWindowRect(handle, out var rect))
        {
            double cx = (rect.Left + rect.Right) / 2.0, cy = (rect.Top + rect.Bottom) / 2.0;
            var monitor = MonitorEnumerator.Enumerate().OrderBy(m =>
                Math.Pow(Math.Clamp(cx, m.X, m.X + m.Width) - cx, 2) +
                Math.Pow(Math.Clamp(cy, m.Y, m.Y + m.Height) - cy, 2)).FirstOrDefault();
            if (monitor != null)
            {
                width = monitor.WorkWidth * 96.0 / monitor.DpiX;
                height = monitor.WorkHeight * 96.0 / monitor.DpiY;
            }
        }
        var size = SettingsPagePolicy.Fit(width, height);
        MinWidth = Math.Min(620, size.Width);
        MinHeight = Math.Min(400, size.Height);
        MaxWidth = size.Width;
        MaxHeight = size.Height;
        Width = Math.Min(Width, size.Width);
        Height = Math.Min(Height, size.Height);
    }

    void BuildPlacement()
    {
        foreach (var monitor in _host.Monitors())
        {
            var choice = new RadioButton { Content = monitor.Label, Tag = monitor, GroupName = "Monitors", MaxWidth = 300 };
            choice.Checked += Monitor_Changed;
            MonitorOptions.Children.Add(choice);
        }
        foreach (var (anchor, label) in new[] {
            (DockAnchor.TopLeft, "左上"), (DockAnchor.TopCenter, "顶部"), (DockAnchor.TopRight, "右上"),
            (DockAnchor.LeftCenter, "左侧"), (DockAnchor.RightCenter, "右侧"),
            (DockAnchor.BottomLeft, "左下"), (DockAnchor.BottomCenter, "底部"), (DockAnchor.BottomRight, "右下") })
        {
            var choice = new RadioButton { Content = label, Tag = anchor, GroupName = "Dock" };
            choice.Checked += Dock_Changed;
            DockOptions.Children.Add(choice);
        }
    }

    public void RefreshFromIsland()
    {
        _loading = true;
        try
        {
            var settings = _vm.Settings;
            ScaleSlider.Value = AppearancePolicy.ToPercent(settings.IslandScale);
            ScaleValue.Text = $"{ScaleSlider.Value:0}%";
            SkinGlass.IsChecked = AppearancePolicy.ParseSkin(settings.IslandSkin) == IslandSkin.Glass;
            SkinDefault.IsChecked = SkinGlass.IsChecked != true;
            var perf = AppearancePolicy.ParsePerformance(settings.PerformanceMode);
            PerfAuto.IsChecked = perf == PerformanceProfile.Auto;
            PerfQuality.IsChecked = perf == PerformanceProfile.Quality;
            PerfPowerSave.IsChecked = perf == PerformanceProfile.PowerSave;
            LiveWidthSlider.Value = AppearancePolicy.ClampLiveTranslateWidth(settings.LiveTranslateWidth);
            LiveHeightSlider.Value = AppearancePolicy.ClampLiveTranslateHeight(settings.LiveTranslateHeight);
            LiveWidthValue.Text = $"{LiveWidthSlider.Value:0}";
            LiveHeightValue.Text = $"{LiveHeightSlider.Value:0}";
            var direction = TranslatePolicy.Parse(settings.TranslateDirection);
            DirAuto.IsChecked = direction == TranslateDirection.Auto;
            DirZhEn.IsChecked = direction == TranslateDirection.ChineseToEnglish;
            DirEnZh.IsChecked = direction == TranslateDirection.EnglishToChinese;
            DirJaZh.IsChecked = direction == TranslateDirection.JapaneseToChinese;
            SelectTag(LiveSourceLang, settings.LiveSourceLanguage);
            SelectTag(LiveTargetLang, settings.LiveTargetLanguage);
            NoticeToggle.IsChecked = settings.NotificationCenter;
            StealthToggle.IsChecked = settings.Stealth;
            LiveToggle.IsChecked = _host.LiveOpen;
            ActLiveTranslate.Content = _host.LiveOpen ? "停止实时翻译" : "实时翻译";
            ActCamera.Content = _host.CameraOpen ? "关闭摄像头" : "摄像头";
            ActRecall.IsEnabled = _host.HasTranslation;
            HideCurrent.IsEnabled = _vm.HasSuggestedProcess;
            HideCurrent.Content = _vm.SuggestedButtonLabel;
            foreach (RadioButton choice in MonitorOptions.Children)
            {
                var monitor = (SettingsMonitor)choice.Tag;
                choice.IsChecked = string.IsNullOrEmpty(settings.MonitorDeviceName) ? monitor.Primary
                    : string.Equals(settings.MonitorDeviceName, monitor.DeviceName, StringComparison.OrdinalIgnoreCase);
            }
            foreach (RadioButton choice in DockOptions.Children)
                choice.IsChecked = (DockAnchor)choice.Tag == _host.Anchor;
            // 激活、切页和即时操作绝不覆盖未保存接口草稿。
            if (!_vm.IsApiDirty)
                SyncApiFromViewModel(reload: true);
            if (AppsPage.Visibility == Visibility.Visible)
                FillApps();
        }
        finally { _loading = false; }
    }

    void SyncApiFromViewModel(bool reload)
    {
        var previous = _loading;
        _loading = true;
        try
        {
            if (reload)
                _vm.ReloadApi();
            foreach (var button in new[] { ApiDefault, ApiCustom, ApiLibre, ApiAzure, ApiDeepL })
                button.IsChecked = (string)button.Tag == _vm.DraftKind.ToString();
            FillApiDraft();
            SyncApiStatus();
        }
        finally { _loading = previous; }
    }

    void SyncApiStatus()
    {
        ApiStatus.Text = _vm.ApiStatus;
        ApiSave.IsEnabled = ApiRevert.IsEnabled = _vm.IsApiDirty;
        FooterStatus.Text = _vm.FooterStatus;
    }

    void Navigation_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (AppearancePage == null || Navigation.SelectedItem is not ListBoxItem item) return;
        var section = (string)item.Tag;
        foreach (var (key, page, title, description) in new[] {
            ("Appearance", AppearancePage, "外观与停靠", "调整岛的比例、材质与桌面位置。"),
            ("Translation", TranslationPage, "翻译", "实时字幕与翻译接口，各自清晰掌控。"),
            ("Notifications", NotificationsPage, "通知", "只接收你选择开启的提醒。"),
            ("Apps", AppsPage, "隐身与应用", "控制何时收起，保持专注。"),
            ("Tools", ToolsPage, "快捷工具", "常用动作，一步直达。") })
        {
            page.Visibility = section == key ? Visibility.Visible : Visibility.Collapsed;
            if (section == key) { PageTitle.Text = title; PageDescription.Text = description; }
        }
        BodyScroll.ScrollToTop();
        if (section == "Apps") FillApps();
    }

    void Scale_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (_loading) return;
        _host.Scale(AppearancePolicy.FromPercent(e.NewValue));
        ScaleValue.Text = $"{e.NewValue:0}%";
    }
    void ScaleReset_Click(object sender, RoutedEventArgs e) => ScaleSlider.Value = 100;
    void Skin_Changed(object sender, RoutedEventArgs e)
    {
        if (!_loading) _host.Skin(SkinGlass.IsChecked == true ? IslandSkin.Glass : IslandSkin.Default);
    }
    void Perf_Changed(object sender, RoutedEventArgs e)
    {
        if (!_loading && sender is RadioButton { Tag: string tag } && Enum.TryParse<PerformanceProfile>(tag, out var profile))
            _host.Performance(profile);
    }
    void LiveSize_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (_loading) return;
        LiveWidthValue.Text = $"{LiveWidthSlider.Value:0}";
        LiveHeightValue.Text = $"{LiveHeightSlider.Value:0}";
        _host.LiveTranslateSize(LiveWidthSlider.Value, LiveHeightSlider.Value);
    }
    void LiveSizeReset_Click(object sender, RoutedEventArgs e)
    {
        LiveWidthSlider.Value = AppearancePolicy.DefaultLiveTranslateWidth;
        LiveHeightSlider.Value = AppearancePolicy.DefaultLiveTranslateHeight;
    }
    void LiveLang_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (_loading) return;
        _host.LiveLanguages(TagOf(LiveSourceLang), TagOf(LiveTargetLang));
    }

    static string TagOf(ComboBox box) => (box.SelectedItem as ComboBoxItem)?.Tag as string ?? "";

    static void SelectTag(ComboBox box, string? tag)
    {
        foreach (ComboBoxItem item in box.Items)
            if (string.Equals(item.Tag as string, tag, StringComparison.OrdinalIgnoreCase))
            {
                box.SelectedItem = item;
                return;
            }
        box.SelectedIndex = 0;
    }

    void Direction_Changed(object sender, RoutedEventArgs e)
    {
        if (!_loading && sender is RadioButton { Tag: string tag } && Enum.TryParse<TranslateDirection>(tag, out var direction))
            _host.Direction(direction);
    }
    void Monitor_Changed(object sender, RoutedEventArgs e)
    {
        if (_loading || sender is not RadioButton { Tag: SettingsMonitor monitor }) return;
        _host.Monitor(monitor.Primary ? null : monitor.DeviceName);
        RefreshFromIsland();
    }
    void Dock_Changed(object sender, RoutedEventArgs e)
    {
        if (!_loading && sender is RadioButton { Tag: DockAnchor anchor }) _host.Dock(anchor);
    }
    void Live_Click(object sender, RoutedEventArgs e) { _host.Live(); RefreshFromIsland(); }
    void Notice_Click(object sender, RoutedEventArgs e) { _host.Notifications(); RefreshFromIsland(); }
    void Stealth_Click(object sender, RoutedEventArgs e) { _host.Stealth(); RefreshFromIsland(); }
    void Tool_Click(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string action }) { _host.Tool(action); RefreshFromIsland(); }
    }

    void FillApiDraft()
    {
        var previous = _loading; _loading = true;
        try
        {
            var api = _vm.CurrentDraft;
            var kind = _vm.DraftKind;
            ApiUrl.Text = api.BaseUrl ?? "";
            ApiModel.Text = api.Model ?? "";
            ApiKey.Password = api.ApiKey ?? "";
            ApiRegion.Text = api.Region ?? "";
            ProviderHint.Text = _vm.ProviderHint;
            ApiFields.Visibility = kind == TranslateApiKind.Default ? Visibility.Collapsed : Visibility.Visible;
            ApiUrl.Visibility = ApiUrlLabel.Visibility = ApiUrlHelp.Visibility = kind is TranslateApiKind.Custom or TranslateApiKind.Libre ? Visibility.Visible : Visibility.Collapsed;
            ApiModel.Visibility = ApiModelLabel.Visibility = kind == TranslateApiKind.Custom ? Visibility.Visible : Visibility.Collapsed;
            ApiRegion.Visibility = ApiRegionLabel.Visibility = kind == TranslateApiKind.Azure ? Visibility.Visible : Visibility.Collapsed;
            ApiKeyLabel.Content = kind == TranslateApiKind.Libre ? "API 密钥（实例未启用密钥时可空）" : "API 密钥";
        }
        finally { _loading = previous; }
    }

    void Api_Changed(object sender, RoutedEventArgs e)
    {
        if (_loading || sender is not RadioButton { Tag: string tag } || !Enum.TryParse<TranslateApiKind>(tag, out var kind)) return;
        _vm.SwitchProvider(kind, ApiUrl.Text, ApiModel.Text, ApiKey.Password, ApiRegion.Text);
        FillApiDraft();
        SyncApiStatus();
    }
    void ApiText_Changed(object sender, TextChangedEventArgs e) { if (!_loading) { _vm.MarkApiDirty(); SyncApiStatus(); } }
    void ApiKey_Changed(object sender, RoutedEventArgs e) { if (!_loading) { _vm.MarkApiDirty(); SyncApiStatus(); } }

    bool SaveApi()
    {
        if (!_vm.TrySaveApi(ApiUrl.Text, ApiModel.Text, ApiKey.Password, ApiRegion.Text))
        {
            SyncApiStatus();
            Navigation.SelectedIndex = 1;
            BodyScroll.ScrollToBottom();
            return false;
        }
        SyncApiFromViewModel(reload: false);
        return true;
    }
    void ApiSave_Click(object sender, RoutedEventArgs e) => SaveApi();
    void ApiRevert_Click(object sender, RoutedEventArgs e) => SyncApiFromViewModel(reload: true);

    void FillApps()
    {
        HideList.Children.Clear();
        RunningApps.Children.Clear();
        var listed = _vm.GetHideList();
        foreach (var process in listed)
        {
            var name = HidePolicy.NormalizeProcess(process);
            var button = Chip($"{name}  ×", $"从隐身名单移除 {name}");
            button.Click += (_, _) =>
            {
                if (!_vm.TryRemoveHideProcess(name)) return;
                FillApps();
                HideStatus.Text = _vm.HideStatus;
            };
            HideList.Children.Add(button);
        }
        if (listed.Count == 0) HideList.Children.Add(new TextBlock { Text = "尚未添加应用。", Opacity = 0.6 });

        if (_vm.TryGetRunningCandidates(out var candidates))
        {
            foreach (var name in candidates)
            {
                var button = Chip(name, $"将 {name} 加入隐身名单");
                button.Click += (_, _) => AddProcess(name);
                RunningApps.Children.Add(button);
            }
            if (candidates.Count == 0) RunningApps.Children.Add(new TextBlock { Text = "暂无可添加的运行窗口。", Opacity = 0.6 });
        }
        else
        {
            HideStatus.Text = _vm.HideStatus;
        }
    }

    static Button Chip(string text, string accessibleName)
    {
        var button = new Button { Content = new TextBlock { Text = text, TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap }, MaxWidth = 280, Margin = new Thickness(0, 0, 8, 8), ToolTip = accessibleName };
        System.Windows.Automation.AutomationProperties.SetName(button, accessibleName);
        return button;
    }

    void AddProcess(string raw)
    {
        bool added = _vm.TryAddHideProcess(raw);
        HideStatus.Text = _vm.HideStatus;
        if (!added) return;
        HideName.Clear();
        FillApps();
    }

    void HideName_KeyDown(object sender, KeyEventArgs e) { if (e.Key == Key.Enter) { AddProcess(HideName.Text); e.Handled = true; } }
    void HideAdd_Click(object sender, RoutedEventArgs e) => AddProcess(HideName.Text);
    void HideCurrent_Click(object sender, RoutedEventArgs e) { if (_vm.HasSuggestedProcess) AddProcess(_vm.SuggestedProcess); }
    void HideRefresh_Click(object sender, RoutedEventArgs e) => FillApps();
    void HideBrowse_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new Microsoft.Win32.OpenFileDialog { Title = "选择要加入隐身名单的程序", Filter = "程序 (*.exe)|*.exe", CheckFileExists = true };
        try { if (dialog.ShowDialog(this) == true) AddProcess(dialog.FileName); }
        catch { HideStatus.Text = "无法打开文件选择器；请手动填写进程名。"; }
    }

    void OnClosing(object? sender, CancelEventArgs e)
    {
        if (!_vm.IsApiDirty || _allowClose) return;
        e.Cancel = true;
        UnsavedPrompt.Visibility = Visibility.Visible;
        Navigation.IsEnabled = BodyScroll.IsEnabled = CloseButton.IsEnabled = false;
        ContinueEditing.Focus();
    }
    void Close_Click(object sender, RoutedEventArgs e) => Close();
    void SaveClose_Click(object sender, RoutedEventArgs e)
    {
        if (SaveApi()) { _allowClose = true; Close(); }
        else Continue_Click(sender, e);
    }
    void DiscardClose_Click(object sender, RoutedEventArgs e) { _allowClose = true; Close(); }
    void Continue_Click(object sender, RoutedEventArgs e)
    {
        UnsavedPrompt.Visibility = Visibility.Collapsed;
        Navigation.IsEnabled = BodyScroll.IsEnabled = CloseButton.IsEnabled = true;
        Navigation.SelectedIndex = 1;
        ApiSave.Focus();
    }
    void Window_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Escape) return;
        if (UnsavedPrompt.Visibility == Visibility.Visible) Continue_Click(sender, e); else Close();
        e.Handled = true;
    }
    void Header_MouseDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton != MouseButton.Left || CloseButton.IsMouseOver) return;
        try { DragMove(); } catch (InvalidOperationException) { return; }
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect)) return;
        var screens = MonitorEnumerator.Enumerate().Select(m => new TrayScreen(m.X, m.Y, m.Width, m.Height,
            m.WorkX, m.WorkY, m.WorkWidth, m.WorkHeight, m.DpiX, m.DpiY, m.IsPrimary)).ToArray();
        var placed = WindowDrag.KeepVisible(rect.Left, rect.Top, rect.Right - rect.Left, rect.Bottom - rect.Top, screens);
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, placed.X, placed.Y, 0, 0,
            NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
    }
}
