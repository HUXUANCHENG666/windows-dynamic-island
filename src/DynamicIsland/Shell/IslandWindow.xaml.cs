using DynamicIsland.Core.Geometry;
using System.Collections.Generic;
using System.Diagnostics;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Threading;
using DynamicIsland.Core.Camera;
using DynamicIsland.Core.Formatting;
using DynamicIsland.Core.Ipc;
using DynamicIsland.Core.LiveTranslate;
using DynamicIsland.Core.Motion;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Notifications;
using DynamicIsland.Core.SystemState;
using DynamicIsland.Core.Timer;
using DynamicIsland.Core.Translation;
using DynamicIsland.Native;
using DynamicIsland.Services;
using DynamicIsland.Visuals;
using Microsoft.Win32;

namespace DynamicIsland.Shell;

public partial class IslandWindow : Window
{
    readonly AppSettingsHost _settings;
    readonly IslandDirector _director = new();
    readonly IslandAnimator _animator = new();
    readonly IslandTimer _timer = new();
    readonly MediaService _media;
    readonly VolumeService _volume;
    readonly PowerService _power;
    readonly NotificationCenterService _notifications;
    readonly Translator _translator = new();
    readonly TranslateSession _translate = new();
    readonly CameraSession _camera;
    readonly LiveTranslateService _liveTranslate;
    readonly LiveTranslateCaptionChain _liveCaptions = new();
    readonly FullscreenWatcher _watcher = new();
    readonly DynamicIsland.Core.Media.TimelineEstimator _timeline = new();
    CancellationTokenSource? _translateCts;
    readonly LiveTranslationPump _livePump;
    readonly HashSet<Task> _clipboardTasks = new();
    bool _shutdown;
    TrayController? _tray;
    DispatcherTimer? _slow;
    DispatcherTimer? _topmost;
    DispatcherTimer? _hideSweep;
    DispatcherTimer? _coverConfirm;
    readonly OcclusionLatch _occlusion = new();
    bool _lastHide;
    SettingsWindow? _settingsWindow;
    bool _timerPinned;
    bool _announceFinish;
    bool _renderLive;
    bool _slowLive;
    bool _trackingLeave;
    bool _servicesStarted;
    bool _inPulse;
    bool _positioning;
    bool _deviceOpen;
    bool _dragArmed;
    bool _dragging;
    readonly List<ThrowMath.DragSample> _dragSamples = new();
    readonly Stopwatch _dragClock = Stopwatch.StartNew();
    readonly LiquidBounce _bounce = new();
    readonly LiquidSurface _liquid = new();
    readonly LiquidOptics _optics = new();
    GlassGeometry _glassGeometry;
    readonly GlassRefractionBuffer _refraction = new();
    DateTime _lastCaptureUtc;
    bool _liquidWasMoving;
    double _glassPillW;
    double _glassPillH;
    readonly ScaleTransform _pillScale = new(1, 1);
    DropShadowEffect? _pillShadow;
    BitmapCache? _pillCache;
    bool _motionEffectsOff;
    int _frameCount;
    double _frameWindow;
    bool _throwActive;
    ThrowMath.Body _throwBody;
    PixelRect _throwWork;
    double _throwHalfW;
    double _throwHalfH;
    double _throwOffsetX;
    double _throwOffsetY;
    bool _gliding;
    double _glideFromX;
    double _glideFromY;
    double _glideToX;
    double _glideToY;
    double _glideElapsed;
    bool _eatClick;
    NotificationCard? _toastCard;
    IslandMode _trackedMode = IslandMode.Idle;
    bool _clipboardHooked;
    IntPtr _foreignForeground;
    DockAnchor _anchor = DockAnchor.TopCenter;
    IslandOrientation _orientation = IslandOrientation.Horizontal;
    NativeMethods.POINT _pressCursor;
    int _pressX;
    int _pressY;
    PixelRect _placed;
    TimeSpan _lastRender;
    double _wavePhase;
    DateTime _lastTimerSaveUtc;

    public DynamicIsland.Core.Settings.AppSettings Settings => _settings.Settings;
    public string? ForeignProcess { get; private set; }
    public bool CameraIsOpen => _deviceOpen || _director.CameraOpen || _director.Mode == IslandMode.Camera;
    public bool LiveTranslateIsOpen => _liveTranslate.IsRunning || _director.LiveTranslateOpen || _director.Mode == IslandMode.LiveTranslate;
    public Geometry? HitGeometry { get; set; }
    public StreamGeometry? SlopGeometry { get; set; }

    public IslandWindow(DynamicIsland.Core.Settings.AppSettings settings)
    {
        settings.Timer ??= new();
        settings.HideProcesses ??= new();
        settings.Docks ??= new();
        _settings = new AppSettingsHost(settings);
        InitializeComponent();
        _refraction.FrameReady = () =>
        {
            if (_shutdown || Dispatcher.HasShutdownStarted) return;
            Dispatcher.BeginInvoke(() =>
            {
                if (!_shutdown && _refraction.PresentReady())
                    GlassSkin.UpdateRefraction(this, _refraction.Image, _refraction.Shade, _refraction.GpuImage);
            }, DispatcherPriority.Render);
        };
        PillHost.RenderTransform = _pillScale;
        AppearancePolicy.Sanitize(settings);
        _animator.Scale = settings.IslandScale;
        var startupHost = IslandMetrics.HostDip(IslandOrientation.Horizontal, settings.IslandScale);
        Width = startupHost.Width;
        Height = startupHost.Height;
        FontFamily = new FontFamily(IslandFonts.Ui);
        Pill.Fill = Theme.IslandFill;
        _pillShadow = new DropShadowEffect
        {
            Color = Colors.Black,
            BlurRadius = 18,
            ShadowDepth = 7,
            Direction = 270,
            Opacity = 0.48,
            RenderingBias = RenderingBias.Performance
        };
        Pill.Effect = _pillShadow;
        _pillCache = new BitmapCache { EnableClearType = false, SnapsToDevicePixels = false };
        PillStroke.Stroke = Theme.Hairline;
        PillStroke.StrokeThickness = 1.6;
        ContentHost.Background = Brushes.Transparent;
        ApplySkin(AppearancePolicy.ParseSkin(settings.IslandSkin));

        _announceFinish = _timer.Import(settings.Timer, DateTime.UtcNow);
        _timerPinned = settings.Timer.Pinned || _timer.IsRunning || _timer.IsCompleted;
        _director.SetAmbient(AmbientPolicy.Choose(false, false, _timerPinned));
        if (settings.Stealth)
            _director.SetOccluded(true, DateTime.UtcNow);
        _animator.PlayIntro();
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _orientation);
        TranslateNotice.SetDirection(TranslatePolicy.Parse(settings.TranslateDirection));

        _media = new MediaService(Dispatcher);
        _camera = new CameraSession(Dispatcher);
        _camera.Frame += (pixels, width, height) => CameraNotice.SetFrame(pixels, width, height);
        _livePump = new LiveTranslationPump((request, api, token) => _translator.TranslateAsync(request, api, token), action =>
        {
            if (_shutdown || Dispatcher.HasShutdownStarted || Dispatcher.HasShutdownFinished) return;
            try { Dispatcher.BeginInvoke(() => { if (!_shutdown && !Dispatcher.HasShutdownStarted) action(); }); }
            catch (InvalidOperationException) when (Dispatcher.HasShutdownStarted || Dispatcher.HasShutdownFinished) { }
        });
        _livePump.Completed += (work, result) =>
        {
            if (!_director.LiveTranslateOpen || !_liveCaptions.Complete(work.CaptionId, result, work.Recognized)) return;
            LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
            LiveTranslateNotice.ShowStatus(_liveCaptions.HasPending ? LiveTranslateCopy.Translating : LiveTranslateCopy.Listening, true, null, false);
            Nudge();
        };
        _livePump.Failed += work =>
        {
            if (!_director.LiveTranslateOpen || !_liveCaptions.FailRevision(work.CaptionId, work.Recognized)) return;
            LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
            LiveTranslateNotice.ShowStatus("翻译暂不可用；原文与已有译文已保留。", true, null, false);
        };
        _livePump.Diagnostic += message =>
        {
            Log.Info($"live-translate request {message}");
            if (message.StartsWith("translate: ", StringComparison.Ordinal))
                ShowTranslateFault(message["translate: ".Length..]);
        };
        _liveTranslate = new LiveTranslateService(Dispatcher);
        _liveTranslate.Status += OnLiveTranslateStatus;
        _liveTranslate.Transcript += OnLiveTranslateTranscript;
        _volume = new VolumeService(Dispatcher);
        _power = new PowerService(Dispatcher);
        _notifications = new NotificationCenterService(Dispatcher);
        _notifications.Arrived += (_, card) => ShowIncoming(card);
        _notifications.AccessLost += (_, access) => ExplainNotificationAccess(access, openSettings: false);
        _media.Changed += (_, _) => OnMedia();
        _volume.Changed += (_, reading) =>
        {
            VolumeNotice.SetVolume(reading);
            _director.PushNotice(IslandMode.Volume, DateTime.UtcNow);
            Nudge();
        };
        _power.Announced += (_, announcement) =>
        {
            BatteryNotice.SetBattery(announcement);
            _director.PushNotice(IslandMode.Battery, DateTime.UtcNow);
            Nudge();
        };

        Wire();
        Opacity = 0;
        Left = SystemParameters.VirtualScreenLeft + Math.Max(0, (SystemParameters.PrimaryScreenWidth - Width) / 2);
        Top = SystemParameters.VirtualScreenTop;
    }

    internal void AttachTray(TrayController tray)
    {
        _tray = tray;
        UpdateTooltip();
    }

    public async Task StartServicesAsync()
    {
        _servicesStarted = true;
        try { await _media.StartAsync(); }
        catch (Exception ex) { Log.Error("media", ex); }
        try { _volume.Start(); }
        catch (Exception ex) { Log.Error("volume", ex); }
        try { _power.Start(); }
        catch (Exception ex) { Log.Error("power", ex); }
        if (Settings.NotificationCenter)
        {
            try { await EnableNotificationCenterAsync(prompt: false); }
            catch (Exception ex) { Log.Info(NotificationLog.Failed(ex.HResult)); }
        }
        EvaluateHide();
    }

    public void HandleCommand(ClientCommand command)
    {
        switch (command.Cmd)
        {
            case "toast":
                ShowToast(string.IsNullOrWhiteSpace(command.Title) ? "通知" : command.Title, command.Body);
                break;
            case "timer" when command.Mode == "stopwatch":
                OpenStopwatch();
                break;
            case "timer":
                OpenCountdown(command.Minutes <= 0 ? 25 : command.Minutes);
                break;
            default:
                _director.Click(DateTime.UtcNow);
                Nudge();
                break;
        }
    }

    public void TrayClick()
    {
        _director.TrayClick(DateTime.UtcNow);
        Nudge();
    }

    DateTime _lastTranslateFault;

    /// <summary>翻译失败时在岛上说一句，省得用户去翻日志；十秒内只提示一次。</summary>
    void ShowTranslateFault(string message)
    {
        var now = DateTime.UtcNow;
        if (now - _lastTranslateFault < TimeSpan.FromSeconds(10))
            return;
        _lastTranslateFault = now;
        string shortText = message.Length > 30 ? message[..30] + "…" : message;
        ShowToast("翻译没成", shortText);
    }

    public void ShowToast(string title, string body, TimeSpan? hold = null)
    {
        _toastCard = null;
        ToastNotice.SetToast(title, body);
        _director.PushNotice(IslandMode.Toast, DateTime.UtcNow, hold);
        Nudge();
    }

    public void ToggleNotificationCenter()
    {
        if (Settings.NotificationCenter)
        {
            Settings.NotificationCenter = false;
            SettingsStore.Save(Settings);
            _notifications.Stop();
            ShowToast(NotificationCopy.Title, NotificationCopy.Closed);
            return;
        }

        if (!Settings.NotificationCenterExplained)
        {
            Settings.NotificationCenterExplained = true;
            SettingsStore.Save(Settings);
            ShowToast(NotificationCopy.Title, NotificationCopy.FirstUse, NoticePolicy.GuidanceHold);
        }

        _ = EnableNotificationCenterAsync(prompt: true);
    }

    async Task EnableNotificationCenterAsync(bool prompt)
    {
        NotificationAccess access;
        try
        {
            access = prompt
                ? await _notifications.RequestAccessAsync()
                : _notifications.ReadAccess();
        }
        catch (Exception ex)
        {
            Log.Info(NotificationLog.Failed(ex.HResult));
            access = NotificationAccess.Unavailable;
        }

        Log.Info(NotificationLog.Access(access));
        if (!NotificationAccessPolicy.MayListen(true, access))
        {
            _notifications.Stop();
            if (prompt)
            {
                Settings.NotificationCenter = false;
                SettingsStore.Save(Settings);
            }

            ExplainNotificationAccess(access, openSettings: prompt && access == NotificationAccess.Denied);
            return;
        }

        Settings.NotificationCenter = true;
        SettingsStore.Save(Settings);
        _notifications.Start();
        if (prompt)
            ShowToast(NotificationCopy.Title, NotificationCopy.Allowed, NoticePolicy.GuidanceHold);
    }

    void ExplainNotificationAccess(NotificationAccess access, bool openSettings)
    {
        string body = access switch
        {
            NotificationAccess.Denied => NotificationCopy.Denied,
            NotificationAccess.Unavailable => NotificationCopy.Unavailable,
            NotificationAccess.Allowed => NotificationCopy.Allowed,
            _ => NotificationCopy.Unspecified
        };
        ShowToast(NotificationCopy.Title, body, NoticePolicy.GuidanceHold);
        if (openSettings)
            NotificationActivator.OpenPrivacySettings();
    }

    void ShowIncoming(NotificationCard card)
    {
        _toastCard = card;
        ToastNotice.SetIncoming(card.AppName, card.Title, card.Summary);
        _director.PushNotice(IslandMode.Toast, DateTime.UtcNow);
        Nudge();
    }

    async Task OpenNotificationAsync(NotificationCard card)
    {
        bool opened = false;
        try
        {
            opened = await _notifications.OpenAsync(card);
        }
        catch (Exception ex)
        {
            Log.Info(NotificationLog.Failed(ex.HResult));
        }

        if (!opened)
            ShowToast(NotificationCopy.Title, NotificationCopy.OpenFailed);
    }

    public void OpenStopwatch()
    {
        _timer.SetMode(TimerMode.Stopwatch);
        _timer.Start();
        PinTimer(expand: true);
    }

    public void OpenCountdown(int minutes)
    {
        _timer.SetMode(TimerMode.Countdown);
        _timer.Reset();
        _timer.SetCountdownMinutes(minutes);
        _timer.Start();
        PinTimer(expand: true);
    }

    internal DockAnchor CurrentAnchor => _anchor;
    internal void SetDockAnchor(DockAnchor anchor)
    {
        var monitor = ResolveMonitor(MonitorEnumerator.Enumerate());
        if (monitor == null) return;
        Settings.Docks ??= new();
        DockStore.Remember(Settings.Docks, monitor.DeviceName, anchor);
        SettingsStore.Save(Settings);
        _placed = default;
        Position();
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _orientation);
        Nudge();
    }

    public void SelectMonitor(string? deviceName)
    {
        Settings.MonitorDeviceName = deviceName;
        SettingsStore.Save(Settings);
        Position();
    }

    public void ExitApp()
    {
        SaveTimer();
        ReleaseCamera(collapseUi: false);
        StopLiveTranslate(collapseUi: false);
        _tray?.Dispose();
        _tray = null;
        _media.Dispose();
        _volume.Dispose();
        _power.Dispose();
        _notifications.Dispose();
        Close();
    }

    public void OpenSettings()
    {
        if (_settingsWindow is { IsVisible: true })
        {
            _settingsWindow.Activate();
            _settingsWindow.RefreshFromIsland();
            return;
        }

        _settingsWindow = new SettingsWindow(this);
        _settingsWindow.Closed += (_, _) => _settingsWindow = null;
        _settingsWindow.Show();
    }

    public void SetLiveLanguages(string source, string target)
    {
        Settings.LiveSourceLanguage = string.IsNullOrWhiteSpace(source) ? "auto" : source.Trim();
        Settings.LiveTargetLanguage = string.IsNullOrWhiteSpace(target) ? "zh-CN" : target.Trim();
        SettingsStore.Save(Settings);
    }

    public void SetTranslateDirection(DynamicIsland.Core.Translation.TranslateDirection direction)
    {
        Settings.TranslateDirection = DynamicIsland.Core.Translation.TranslatePolicy.ToSetting(direction);
        SettingsStore.Save(Settings);
        TranslateNotice.SetDirection(direction);
    }

    internal void SetTranslateProviders(TranslateApiOptions active, IReadOnlyList<TranslateApiOptions> profiles)
    {
        foreach (var profile in profiles) TranslateProviderSettings.Save(Settings, profile);
        TranslateProviderSettings.Save(Settings, active);
        SettingsStore.Save(Settings);
        _livePump.ChangeProvider(active);
    }

    public void SetTranslateApi(TranslateApiKind kind, string? url, string? model, string? key)
    {
        Settings.TranslateApi = TranslateApiPolicy.ToSetting(kind);
        Settings.TranslateApiUrl = string.IsNullOrWhiteSpace(url) ? null : url.Trim();
        Settings.TranslateApiModel = string.IsNullOrWhiteSpace(model) ? null : model.Trim();
        Settings.TranslateApiKey = string.IsNullOrWhiteSpace(key) ? null : key.Trim();
        SettingsStore.Save(Settings);
    }

    public void SetIslandScale(double scale)
    {
        scale = AppearancePolicy.ClampScale(scale);
        Settings.IslandScale = scale;
        SettingsStore.Save(Settings);
        _animator.Scale = scale;
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _orientation);
        Position();
        Nudge();
    }

    public void SetIslandSkin(IslandSkin skin)
    {
        Settings.IslandSkin = AppearancePolicy.ToSetting(skin);
        SettingsStore.Save(Settings);
        ApplySkin(skin);
        Nudge();
    }

    void ApplySkin(IslandSkin skin)
    {
        GlassSkin.Apply(this, skin);
        ExpandedMedia.ApplySkin(skin);
        ExpandedTimer.ApplySkin(skin);
        TranslateNotice.ApplySkin(skin);
        if (skin != IslandSkin.Glass)
        {
            Pill.Effect = _pillShadow;
            _liquid.Reset();
            _optics.Reset();
            _liquidWasMoving = false;
            _refraction.Clear();
            GlassSkin.UpdateRefraction(this, null, null);
        }
        SyncCaptureAffinity();
    }

    internal void DecorateGlass(Geometry geometry, double width, double height, double radius)
    {
        _glassGeometry = new GlassGeometry(width, height, radius > 0 ? radius : Math.Min(width, height) * 0.5);
        bool motion = AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass
            && _director.Expanded
            && !_director.ShowAsDot
            && _animator.IsSettled
            && !_dragging
            && !_throwActive
            && !_gliding;
        GlassSkin.Decorate(this, geometry, width, height, motion);
    }

    public void OpenLog()
    {
        try
        {
            Log.Info("log opened");
            Process.Start(new ProcessStartInfo(Log.FilePath) { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            Log.Error("log-open", ex);
        }
    }

    bool CursorOnPill()
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        try
        {
            return HitPill(PointFromScreen(new Point(point.X, point.Y)));
        }
        catch
        {
            return false;
        }
    }

    void ArmCoverConfirm()
    {
        if (_coverConfirm != null)
            return;
        _coverConfirm = new DispatcherTimer { Interval = OcclusionLatch.EngageAfter + TimeSpan.FromMilliseconds(40) };
        _coverConfirm.Tick += (_, _) =>
        {
            DisarmCoverConfirm();
            EvaluateHide();
        };
        _coverConfirm.Start();
    }

    void DisarmCoverConfirm()
    {
        if (_coverConfirm == null)
            return;
        _coverConfirm.Stop();
        _coverConfirm = null;
    }

    public void ToggleStealth()
    {
        Settings.Stealth = !Settings.Stealth;
        SettingsStore.Save(Settings);
        EvaluateHide();
    }

    public void ToggleListedProcess(string? process)
    {
        if (string.IsNullOrWhiteSpace(process))
            return;
        Settings.HideProcesses ??= new();
        HidePolicy.ToggleListed(Settings.HideProcesses, process);
        SettingsStore.Save(Settings);
        EvaluateHide();
    }

    public void RefreshHideList() => EvaluateHide();

    public void TranslateClipboard()
    {
        string text;
        try
        {
            text = System.Windows.Clipboard.ContainsText() ? System.Windows.Clipboard.GetText() : "";
        }
        catch (Exception ex)
        {
            Log.Error("clipboard", ex);
            ShowToast("翻译", "现在读不到剪贴板");
            return;
        }

        var trimmed = text.Trim();
        if (trimmed.Length == 0 || trimmed.Length > TranslatePolicy.MaxInviteChars || !TranslatePolicy.ContainsLanguage(trimmed))
        {
            ShowToast("翻译", "剪贴板里没有可翻译的文字");
            return;
        }

        _translate.SetPending(trimmed);
        TranslateNotice.ShowInvite(trimmed);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        Nudge();
        ConfirmTranslation();
    }

    public void ToggleCamera()
    {
        if (_deviceOpen || _director.CameraOpen || _director.Mode == IslandMode.Camera)
        {
            ReleaseCamera(collapseUi: true);
            Nudge();
            return;
        }

        if (!CameraPolicy.MayStart(userRequested: true, occluded: _director.Occluded))
        {
            ShowToast("摄像头", "先退出全屏或关闭隐身，再打开摄像头");
            return;
        }

        _ = StartCameraAsync();
    }

    public bool HitPill(Point windowPoint)
    {
        double left = System.Windows.Controls.Canvas.GetLeft(PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(PillHost);
        if (double.IsNaN(left))
            left = 0;
        if (double.IsNaN(top))
            top = 0;
        double visX = windowPoint.X - left;
        double visY = windowPoint.Y - top;
        var (x, y) = UnscalePillPoint(visX, visY);
        if (HitGeometry != null && HitGeometry.FillContains(new Point(x, y)))
            return true;
        if (SlopGeometry != null && SlopGeometry.FillContains(new Point(x + IslandMetrics.HitSlop, y + IslandMetrics.HitSlop)))
            return true;
        return false;
    }

    (double X, double Y) UnscalePillPoint(double visualX, double visualY)
    {
        double width = Math.Max(1, PillHost.ActualWidth);
        double height = Math.Max(1, PillHost.ActualHeight);
        double ox = PillHost.RenderTransformOrigin.X * width;
        double oy = PillHost.RenderTransformOrigin.Y * height;
        double sx = Math.Max(0.05, _pillScale.ScaleX);
        double sy = Math.Max(0.05, _pillScale.ScaleY);
        return (ox + (visualX - ox) / sx, oy + (visualY - oy) / sy);
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        var source = (HwndSource)PresentationSource.FromVisual(this)!;
        source.AddHook(WndProc);
        ApplyChrome(source.Handle);
        SyncCaptureAffinity();
        Position();
        _watcher.Start(source.Handle);
        _clipboardHooked = NativeMethods.AddClipboardFormatListener(source.Handle);
        EvaluateHide();
        SystemEvents.DisplaySettingsChanged += OnDisplayChanged;
        _topmost = new DispatcherTimer { Interval = TimeSpan.FromSeconds(4) };
        _topmost.Tick += (_, _) => ReassertTopmost();
        _topmost.Start();
        // 兜底扫描：F11、独占全屏、DPI 变化、显示器热插拔都不一定产生 WinEvent。
        // 真正收起要等覆盖稳定超过 OcclusionLatch，所以这次扫描不会把打开窗口的过渡帧收成小点。
        _hideSweep = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
        _hideSweep.Tick += (_, _) => EvaluateHide();
        _hideSweep.Start();
        _renderLive = true;
        CompositionTarget.Rendering += OnRendering;
    }

    protected override void OnContentRendered(EventArgs e)
    {
        base.OnContentRendered(e);
        if (!_announceFinish)
            return;
        _announceFinish = false;
        ShowToast("时间到", "你离开的时候，倒计时已经结束");
    }

    protected override void OnDpiChanged(DpiScale oldDpi, DpiScale newDpi)
    {
        base.OnDpiChanged(oldDpi, newDpi);
        Position();
        bool transitioning = !_animator.IsSettled;
        _animator.Apply(this, newDpi.DpiScaleX, _anchor, EffectsPolicy.AllowBlur(_director.Expanded && !_director.ShowAsDot, transitioning));
    }

    protected override async void OnClosed(EventArgs e)
    {
        _shutdown = true;
        SyncCaptureAffinity();
        SaveTimer();
        _renderLive = false;
        CompositionTarget.Rendering -= OnRendering;
        _slow?.Stop();
        _topmost?.Stop();
        _hideSweep?.Stop();
        _coverConfirm?.Stop();
        if (_settingsWindow != null) { _settingsWindow.IsEnabled = false; _settingsWindow.Close(); }
        _tray?.Dispose(); _tray = null;
        SystemEvents.DisplaySettingsChanged -= OnDisplayChanged;
        _translateCts?.Cancel();
        CancelLiveTranslations();
        _notifications.Dispose();
        ReleaseCamera(collapseUi: false);
        StopLiveTranslate(collapseUi: false);
        try
        {
            await Task.WhenAll(_liveTranslate.DisposeAsync().AsTask(), _livePump.StopAsync(close: true),
                _refraction.DisposeAsync().AsTask(), Task.WhenAll(_clipboardTasks.ToArray()));
        }
        catch (Exception ex) { Log.Info($"shutdown drain fault type={ex.GetType().Name}"); }
        _watcher.Dispose();
        _translator.Dispose();
        if (_clipboardHooked)
        {
            var hwnd = new WindowInteropHelper(this).Handle;
            if (hwnd != IntPtr.Zero)
                NativeMethods.RemoveClipboardFormatListener(hwnd);
            _clipboardHooked = false;
        }
        Log.Close();
        base.OnClosed(e);
        Application.Current?.Shutdown();
    }

    void Wire()
    {
        PreviewMouseLeftButtonUp += (_, e) =>
        {
            if (!_dragging && !_eatClick)
                return;
            _eatClick = false;
            e.Handled = true;
        };
        TranslateNotice.ConfirmClicked += (_, _) => ConfirmTranslation();
        TranslateNotice.CopyRequested += (_, text) => CopyTranslation(text);
        TranslateNotice.DismissClicked += (_, _) => DismissTranslation();
        TranslateNotice.ResultMenuClosed += (_, _) => OnTranslationMenuClosed();
        TranslateNotice.DirectionClicked += (_, direction) =>
        {
            Settings.TranslateDirection = TranslatePolicy.ToSetting(direction);
            SettingsStore.Save(Settings);
            TranslateNotice.SetDirection(direction);
            if (_translate.SendAuthorized)
                ConfirmTranslation();
        };
        ExpandedMedia.PreviousSessionClicked += (_, _) => _media.SelectRelative(-1);
        ExpandedMedia.NextSessionClicked += (_, _) => _media.SelectRelative(1);
        ExpandedMedia.PlayPauseClicked += (_, _) =>
        {
            _media.OptimisticToggle();
            ExpandedMedia.Apply(_media.Current);
            _ = _media.ToggleAsync();
        };
        ExpandedMedia.NextClicked += (_, _) => _ = _media.NextAsync();
        ExpandedMedia.PreviousClicked += (_, _) => _ = _media.PreviousAsync();
        _media.Unsupported += (_, _) => ShowToast("媒体控制", "这个应用不支持上一首或下一首");
        ExpandedIdle.StopwatchRequested += (_, _) => OpenStopwatch();
        ExpandedIdle.FocusRequested += (_, _) => OpenCountdown(25);
        ExpandedIdle.CameraRequested += (_, _) => ToggleCamera();
        ExpandedIdle.LiveTranslateRequested += (_, _) => ToggleLiveTranslate();
        CameraNotice.CloseRequested += (_, _) => ToggleCamera();
        LiveTranslateNotice.CloseRequested += (_, _) => ToggleLiveTranslate();
        LiveTranslateNotice.CancelRequested += (_, _) => _liveTranslate.CancelDownload();
        ExpandedTimer.ToggleRequested += (_, _) =>
        {
            if (_timer.IsCompleted)
                _timer.Reset();
            _timer.Toggle();
            PinTimer(expand: true);
        };
        ExpandedTimer.ResetRequested += (_, _) =>
        {
            _timer.Reset();
            _timerPinned = false;
            _director.SetAmbient(AmbientPolicy.Choose(_media.Current.IsPlaying, _media.Current.IsOpen, false));
            SaveTimer();
            ExpandedTimer.Render(_timer);
            Nudge();
        };
        ExpandedTimer.MinusRequested += (_, _) => AdjustTimer(-1);
        ExpandedTimer.PlusRequested += (_, _) => AdjustTimer(1);
        ExpandedTimer.StopwatchRequested += (_, _) =>
        {
            _timer.SetMode(TimerMode.Stopwatch);
            PinTimer(expand: true);
        };
        ExpandedTimer.CountdownRequested += (_, _) =>
        {
            _timer.SetMode(TimerMode.Countdown);
            PinTimer(expand: true);
        };
    }

    void PinTimer(bool expand)
    {
        _timerPinned = true;
        _director.SetAmbient(AmbientKind.Timer);
        if (expand)
            _director.Click(DateTime.UtcNow);
        SaveTimer();
        ExpandedTimer.Render(_timer);
        CompactTimer.SetText(TimerLabel());
        Nudge();
    }

    void AdjustTimer(double minutes)
    {
        _timer.AddMinutes(minutes);
        _timerPinned = true;
        SaveTimer();
        ExpandedTimer.Render(_timer);
    }

    void OnMedia()
    {
        var now = _media.Current;
        CompactMedia.SetArt(now.Art);
        ExpandedMedia.Apply(now);
        _timeline.Update(
            now.Position,
            now.Start,
            now.End,
            now.IsPlaying,
            now.TimelineUpdatedUtc == default ? DateTime.UtcNow : now.TimelineUpdatedUtc);
        _director.SetAmbient(AmbientPolicy.Choose(now.IsPlaying, now.IsOpen, _timerPinned));
        UpdateTooltip();
        Nudge();
    }

    void OnDisplayChanged(object? sender, EventArgs e) => Dispatcher.BeginInvoke(Position);

    void Nudge()
    {
        if (_shutdown) return;
        if (_renderLive || _inPulse)
            return;
        Pulse(1.0 / 60.0);
    }

    void OnRendering(object? sender, EventArgs e)
    {
        if (!_renderLive || e is not RenderingEventArgs args || args.RenderingTime == _lastRender)
            return;
        double dt = _lastRender == TimeSpan.Zero ? 1.0 / 60.0 : (args.RenderingTime - _lastRender).TotalSeconds;
        _lastRender = args.RenderingTime;
        Pulse(dt);

        // 只在拖拽/滑行时统计，每秒留一条，用来判断到底是帧率不够还是手感参数不合适。
        _frameCount++;
        _frameWindow += dt;
        if (_frameWindow >= 1.0)
        {
            if (_motionEffectsOff)
                Log.Info($"motion fps {_frameCount / _frameWindow:0.0}");
            _frameCount = 0;
            _frameWindow = 0;
        }
    }

    void OnSlow(object? sender, EventArgs e)
    {
        if (_renderLive)
        {
            CheckPointer();
            return;
        }

        Pulse(0.08);
    }

    void Pulse(double dt)
    {
        if (_shutdown) return;
        if (_inPulse)
            return;
        _inPulse = true;
        try
        {
            PulseCore(dt);
        }
        finally
        {
            _inPulse = false;
        }
    }

    void PulseCore(double dt)
    {
        bool moving = _dragging || _throwActive || _gliding;
        ApplyMotionEffects(moving);

        if (_gliding)
            StepGlide(dt);
        else if (_throwActive)
            StepThrow(dt);
        else if (_dragging)
            MoveWhileDragging();

        CheckPointer();
        var now = DateTime.UtcNow;
        _director.Tick(now);
        PaintTranslationRecall();
        var cameraReason = CameraPolicy.Classify(
            _director.CameraSession,
            _director.Expanded,
            _director.Occluded,
            _dragging || _dragArmed);
        if (_deviceOpen && CameraPolicy.ShouldRelease(cameraReason))
            ReleaseCamera(collapseUi: false);
        if (_timer.ConsumeCompletion())
        {
            SaveTimer();
            ShowToast("时间到", "专注结束");
        }

        if (_trackedMode == IslandMode.Toast && _director.Mode != IslandMode.Toast)
            _toastCard = null;
        _trackedMode = _director.Mode;

        bool transitioning = !_animator.IsSettled;
        bool allowBlur = !moving && EffectsPolicy.AllowBlur(_director.Expanded && !_director.ShowAsDot, transitioning);
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _orientation);
        _animator.Step(dt);
        _animator.Apply(this, CurrentDpi(), _anchor, allowBlur);
        ApplyLiquidMotion(dt, moving);
        UpdateLive(dt);
        if (!_director.Expanded)
            _media.ReleaseSessionPin();
        MaybeSaveTimer(now);
        SyncLoops();
    }

    void ApplyLiquidMotion(double dt, bool moving)
    {
        var (vx, vy) = LiquidVelocity();
        var (originX, originY) = LiquidDrag.TransformOrigin(
            DockedTop(_anchor), DockedBottom(_anchor), DockedLeft(_anchor), DockedRight(_anchor));
        PillHost.RenderTransformOrigin = new Point(originX, originY);

        double left = System.Windows.Controls.Canvas.GetLeft(PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(PillHost);
        if (double.IsNaN(left))
            left = 0;
        if (double.IsNaN(top))
            top = 0;
        double pillW = Math.Max(1, PillHost.ActualWidth);
        double pillH = Math.Max(1, PillHost.ActualHeight);
        double roomLeft = left;
        double roomRight = Math.Max(0, ActualWidth - left - pillW);
        double roomTop = top;
        double roomBottom = Math.Max(0, ActualHeight - top - pillH);
        double roomX = originX <= 0.01 ? roomRight : originX >= 0.99 ? Math.Max(0, roomLeft) : 2 * Math.Min(Math.Max(0, roomLeft), roomRight);
        double roomY = originY <= 0.01 ? roomBottom : originY >= 0.99 ? Math.Max(0, roomTop) : 2 * Math.Min(Math.Max(0, roomTop), roomBottom);
        var (maxX, maxY) = LiquidDrag.MaxFit(pillW, pillH, roomX, roomY);
        _bounce.Step(dt, moving, vx, vy, maxX, maxY);
        _pillScale.ScaleX = _bounce.ScaleX;
        _pillScale.ScaleY = _bounce.ScaleY;

        bool glass = AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass
            && GlassHost.Visibility == Visibility.Visible;
        bool released = !moving && _liquidWasMoving;
        _liquidWasMoving = moving;
        if (glass)
        {
            _liquid.EnsureSize(pillW, pillH);
            double stretch = Math.Abs(_bounce.ScaleX - 1) + Math.Abs(_bounce.ScaleY - 1);
            double sizePulse = Math.Abs(pillW - _glassPillW) + Math.Abs(pillH - _glassPillH);
            if (_glassPillW > 0 && sizePulse > 1)
                _liquid.InjectForce(0.5, 0.5, (float)Math.Min(0.28, sizePulse * 0.004), 0.42f);
            _glassPillW = pillW;
            _glassPillH = pillH;
            _liquid.Step(dt, vx, vy, moving, released, stretch);
            GlassSkin.ApplySurface(this, _liquid, pillW, pillH, vx, vy, moving);
            // 位置、展开弹簧先走完；捕获放后台。展开过程也按当前形状每帧重算玻璃。
            bool resizing = !_animator.IsSettled;
            PresentGlass(dt, left, top, pillW, pillH, originX, originY, moving, resizing);
        }
        else
        {
            if (!moving)
            {
                _liquid.Reset();
                _optics.Reset();
            }
            if (GlassRefraction.Source != null || GlassShade.Source != null || GlassGpu.Source != null)
            {
                _refraction.Clear();
                GlassSkin.UpdateRefraction(this, null, null);
            }
        }
    }

    (double Vx, double Vy) LiquidVelocity()
    {
        double dpi = Math.Max(0.5, CurrentDpi());
        if (_dragging && _dragSamples.Count >= 2)
        {
            var (vx, vy) = ThrowMath.Velocity(_dragSamples);
            return (vx / dpi, vy / dpi);
        }

        if (_throwActive)
            return (_throwBody.Vx / dpi, _throwBody.Vy / dpi);

        if (_gliding)
        {
            const double duration = 0.26;
            if (_glideElapsed >= duration)
                return (0, 0);
            return ((_glideToX - _glideFromX) / (duration * dpi), (_glideToY - _glideFromY) / (duration * dpi));
        }

        return (0, 0);
    }

    void PresentGlass(double dt, double left, double top, double pillW, double pillH, double originX, double originY, bool moving, bool resizing)
    {
        if (!GlassWork.ShouldRefreshVisuals(moving, resizing))
            return;

        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect) || pillW < 8 || pillH < 8)
        {
            GlassSkin.UpdateRefraction(this, null, null);
            return;
        }

        double radius = _glassGeometry.SafeRadius > 0 ? _glassGeometry.SafeRadius : Math.Min(pillW, pillH) * 0.5;
        double dpi = Math.Max(0.5, CurrentDpi());
        int pillLeft = rect.Left + (int)Math.Round(left * dpi);
        int pillTop = rect.Top + (int)Math.Round(top * dpi);
        int pillWidth = Math.Max(1, (int)Math.Round(pillW * dpi));
        int pillHeight = Math.Max(1, (int)Math.Round(pillH * dpi));
        double scaleX = _pillScale.ScaleX;
        double scaleY = _pillScale.ScaleY;
        int visualW = Math.Max(1, (int)Math.Round(pillW * scaleX * dpi));
        int visualH = Math.Max(1, (int)Math.Round(pillH * scaleY * dpi));
        int visualLeft = pillLeft + (int)Math.Round(originX * pillW * (1 - scaleX) * dpi);
        int visualTop = pillTop + (int)Math.Round(originY * pillH * (1 - scaleY) * dpi);

        _optics.Step(dt, visualLeft, visualTop, visualW, visualH, dpi);
        var optics = _optics.Frame(visualW / (double)pillWidth, visualH / (double)pillHeight);
        double age = _lastCaptureUtc == default ? double.MaxValue : (DateTime.UtcNow - _lastCaptureUtc).TotalSeconds;
        // Start capture first. Worker consumes its completion directly, not last tick's UI-dispatched pad.
        if (GlassWork.ShouldCapture(moving, resizing, age, _refraction.CaptureInFlight, _director.LiveTranslateOpen) &&
            _refraction.TryBeginCapture(pillLeft, pillTop, pillWidth, pillHeight, visualLeft, visualTop, visualW, visualH, radius * dpi, dpi))
            _lastCaptureUtc = DateTime.UtcNow;
        // 翻译卡片把玻璃调成磨砂：采样半径放大，背后的画面被柔化，字幕才压得住。
        if (_refraction.TryPresent(pillWidth, pillHeight, radius * dpi, _liquid, moving || resizing, dpi, visualLeft, visualTop, visualW / (double)pillWidth, visualH / (double)pillHeight, optics, _director.LiveTranslateOpen ? 3.5 : 1))
            GlassSkin.UpdateRefraction(this, _refraction.Image, _refraction.Shade, _refraction.GpuImage);

    }

    static bool DockedTop(DockAnchor anchor) =>
        anchor is DockAnchor.TopLeft or DockAnchor.TopCenter or DockAnchor.TopRight;

    static bool DockedBottom(DockAnchor anchor) =>
        anchor is DockAnchor.BottomLeft or DockAnchor.BottomCenter or DockAnchor.BottomRight;

    static bool DockedLeft(DockAnchor anchor) =>
        anchor is DockAnchor.TopLeft or DockAnchor.LeftCenter or DockAnchor.BottomLeft;

    static bool DockedRight(DockAnchor anchor) =>
        anchor is DockAnchor.TopRight or DockAnchor.RightCenter or DockAnchor.BottomRight;


    void UpdateLive(double dt)
    {
        if (_director.Mode == IslandMode.Media && _media.Current.IsOpen)
        {
            var duration = _media.Current.End - _media.Current.Start;
            if (duration < TimeSpan.Zero)
                duration = TimeSpan.Zero;
            if (_director.Expanded)
                ExpandedMedia.SetProgress(_timeline.Estimate(DateTime.UtcNow), duration, _timeline.HasDuration);
            _wavePhase += dt;
            CompactMedia.SetWave(_wavePhase, _servicesStarted ? _volume.ReadPeak() ?? 0.62 : 0.62, _media.Current.IsPlaying);
        }

        if (_director.Mode == IslandMode.Timer)
        {
            if (_director.Expanded)
                ExpandedTimer.Render(_timer);
            else
                CompactTimer.SetText(TimerLabel());
        }

        if (_director.Mode == IslandMode.Idle && _director.Expanded)
            ExpandedIdle.SetClock(DateTime.Now);

        if (_director.Mode == IslandMode.Volume)
            VolumeNotice.RefreshBar();
    }

    string TimerLabel()
    {
        if (_timer.IsCompleted)
            return "时间到";
        return _timer.Mode == TimerMode.Countdown
            ? TimeFormat.Countdown(_timer.Remaining)
            : TimeFormat.Stopwatch(_timer.Display);
    }

    void SyncLoops()
    {
        if (_shutdown) return;
        bool waveform = _director.Mode == IslandMode.Media && _media.Current.IsPlaying;
        bool clock = _director.Mode == IslandMode.Idle && _director.Expanded;
        bool transitioning = !_animator.IsSettled;
        bool expanded = _director.Expanded && !_director.ShowAsDot;
        // 拖拽、甩出、归位都要每帧挪窗口，必须走渲染循环，不能靠定时器（会漂帧）。
        bool glassRipple = AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass
            && GlassHost.Visibility == Visibility.Visible
            && !(_liquid.IsSettled && _optics.IsSettled);
        bool motion = _dragging || _throwActive || _gliding || !_bounce.IsSettled || glassRipple;
        bool glass = AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass
            && GlassHost.Visibility == Visibility.Visible;
        bool animate = glass || motion || EffectsPolicy.UseHighFrameRate(expanded, transitioning, waveform);
        if (animate && !_renderLive)
        {
            _renderLive = true;
            _lastRender = TimeSpan.Zero;
            CompositionTarget.Rendering += OnRendering;
        }
        else if (!animate && _renderLive)
        {
            _renderLive = false;
            Dispatcher.BeginInvoke(() =>
            {
                if (!_renderLive)
                    CompositionTarget.Rendering -= OnRendering;
            });
        }

        bool slow = _director.HasScheduledWork || _timer.IsRunning || waveform || clock || _director.Mode == IslandMode.Timer || glass;
        if ((slow || animate) && !_slowLive)
        {
            _slowLive = true;
            _slow ??= new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(80) };
            _slow.Tick -= OnSlow;
            _slow.Tick += OnSlow;
            _slow.Start();
        }
        else if (!slow && !animate && _slowLive)
        {
            _slowLive = false;
            _slow?.Stop();
        }
    }

    void CheckPointer()
    {
        if (_dragging || _dragArmed || _director.SelectionHold || TranslateNotice.IsResultMenuOpen)
            return;
        if (!_director.PointerInside || !NativeMethods.GetCursorPos(out var point))
            return;
        try
        {
            if (!HitPill(PointFromScreen(new Point(point.X, point.Y))))
                _director.PointerExited(DateTime.UtcNow);
        }
        catch
        {
            // The window can be between DPI changes for a frame.
        }
    }

    IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        switch (msg)
        {
            case NativeMethods.WM_APP_CHECKHIDE:
                _watcher.MarkDelivered();
                EvaluateHide();
                handled = true;
                break;
            case NativeMethods.WM_CLIPBOARDUPDATE:
                OnClipboardInvite();
                handled = true;
                break;
            case NativeMethods.WM_LBUTTONDOWN:
                var press = HitTranslation();
                if (press == DynamicIsland.Core.Translation.TranslationHit.ResultText || HitCaptionScroll())
                    _director.SetTranslationSelection(true);
                if (DynamicIsland.Core.Translation.TranslationGesture.ShouldArmDrag(press, _director.SelectionHold))
                    ArmDrag();
                break;
            case NativeMethods.WM_MOUSEWHEEL:
                if (HitCaptionScroll())
                {
                    LiveTranslateNotice.TryWheel(NativeMethods.SignedHigh(wParam));
                    handled = true;
                }
                break;
            case NativeMethods.WM_LBUTTONUP:
                bool selecting = _director.SelectionHold;
                if (selecting)
                    _director.SetTranslationSelection(false);
                FinishDrag();
                if (selecting && CursorOutsidePill())
                {
                    _director.PointerExited(DateTime.UtcNow);
                    Dispatcher.BeginInvoke(RestoreForeignForegroundIfIdle, DispatcherPriority.ApplicationIdle);
                    if (!_renderLive)
                        SyncLoops();
                }
                break;
            case NativeMethods.WM_CAPTURECHANGED:
                // 鼠标捕获被别的程序抢走时，拖动状态必须复位，
                // 否则岛会停在上一个位置，直到用户再点一下。
                if (_dragArmed)
                {
                    FinishDrag();
                    handled = true;
                }
                break;
            case NativeMethods.WM_MOUSEACTIVATE:
                handled = true;
                // 岛平时不激活。只有点在译文上时才破例，让只读文本框拿到键盘，Ctrl+C 才能复制选区。
                // 扩展样式仍是 NOACTIVATE | TOOLWINDOW，不进任务栏，也不进 Alt+Tab。指针离开后把前台还回去。
                if (DynamicIsland.Core.Translation.TranslationGesture.AllowsFocusForSelection(HitTranslation()))
                {
                    RememberForeignForeground(hwnd);
                    Focusable = true;
                    return (IntPtr)NativeMethods.MA_ACTIVATE;
                }

                return (IntPtr)NativeMethods.MA_NOACTIVATE;
            case NativeMethods.WM_NCHITTEST:
                handled = true;
                try
                {
                    var local = PointFromScreen(new Point(NativeMethods.SignedLow(lParam), NativeMethods.SignedHigh(lParam)));
                    return (IntPtr)(HitPill(local) ? NativeMethods.HTCLIENT : NativeMethods.HTTRANSPARENT);
                }
                catch
                {
                    return (IntPtr)NativeMethods.HTCLIENT;
                }
            case NativeMethods.WM_MOUSEMOVE:
                if (!_trackingLeave)
                {
                    var track = new NativeMethods.TRACKMOUSEEVENT
                    {
                        cbSize = System.Runtime.InteropServices.Marshal.SizeOf<NativeMethods.TRACKMOUSEEVENT>(),
                        dwFlags = NativeMethods.TME_LEAVE,
                        hwndTrack = hwnd
                    };
                    NativeMethods.TrackMouseEvent(ref track);
                    _trackingLeave = true;
                }

                // 宿主窗口比胶囊大得多。点在外面的消息不能当成悬停，否则一切窗口都会把岛弹开再收回。
                if (CursorOnPill())
                    _director.PointerEntered(DateTime.UtcNow);
                else if (!_dragging && !_dragArmed && !_director.SelectionHold && !TranslateNotice.IsResultMenuOpen)
                    _director.PointerExited(DateTime.UtcNow);
                MoveWhileDragging();
                if (!_renderLive)
                    SyncLoops();
                break;
            case NativeMethods.WM_MOUSELEAVE:
                _trackingLeave = false;
                if (_dragging || _dragArmed || _director.SelectionHold || TranslateNotice.IsResultMenuOpen)
                    break;
                _director.PointerExited(DateTime.UtcNow);
                Dispatcher.BeginInvoke(RestoreForeignForegroundIfIdle, DispatcherPriority.ApplicationIdle);
                if (!_renderLive)
                    SyncLoops();
                break;
        }

        return IntPtr.Zero;
    }

    void Position()
    {
        if (_positioning || _dragging)
            return;
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        var monitors = MonitorEnumerator.Enumerate();
        var monitor = ResolveMonitor(monitors);
        if (monitor == null)
            return;

        Settings.Docks ??= new();
        _anchor = DockStore.Recall(Settings.Docks, monitor.DeviceName);
        var orientation = Dock.OrientationOf(_anchor);
        var host = IslandMetrics.HostDip(orientation, _animator.Scale);
        Width = host.Width;
        Height = host.Height;
        if (orientation != _orientation)
        {
            _orientation = orientation;
            ApplyOrientation(orientation == IslandOrientation.Vertical);
        }

        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        var work = WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());
        var pixels = WindowPlacement.ToPixels(Width, Height, monitor.DpiX, monitor.DpiY);
        var rect = SnapMath.Place(_anchor, work, pixels.Width, pixels.Height, monitorRect);
        if (rect == _placed)
            return;
        _positioning = true;
        try
        {
            _placed = rect;
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, rect.X, rect.Y, rect.Width, rect.Height,
                NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_SHOWWINDOW);
            Log.Info($"place {monitor.Label} {_anchor} @ {rect.X},{rect.Y} {rect.Width}x{rect.Height} dpi {monitor.DpiX}");
        }
        finally
        {
            _positioning = false;
        }
    }

    static MonitorDesc? ResolveMonitor(IReadOnlyList<MonitorDesc> monitors, string? deviceName)
    {
        MonitorDesc? monitor = null;
        if (!string.IsNullOrWhiteSpace(deviceName))
        {
            monitor = monitors.FirstOrDefault(item =>
                string.Equals(item.DeviceName, deviceName, StringComparison.OrdinalIgnoreCase));
        }

        return monitor ?? monitors.FirstOrDefault(item => item.IsPrimary) ?? monitors.FirstOrDefault();
    }

    MonitorDesc? ResolveMonitor(IReadOnlyList<MonitorDesc> monitors) =>
        ResolveMonitor(monitors, Settings.MonitorDeviceName);

    void ApplyOrientation(bool vertical)
    {
        CompactMedia.SetVertical(vertical);
        CompactTimer.SetVertical(vertical);
        ExpandedIdle.SetVertical(vertical);
        ExpandedMedia.SetVertical(vertical);
        ExpandedTimer.SetVertical(vertical);
        VolumeNotice.SetVertical(vertical);
        BatteryNotice.SetVertical(vertical);
        ToastNotice.SetVertical(vertical);
        TranslateNotice.SetVertical(vertical);
        CameraNotice.SetVertical(vertical);
        LiveTranslateNotice.SetVertical(vertical);
    }

    void EvaluateHide()
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        var monitor = ResolveMonitor(MonitorEnumerator.Enumerate());
        if (monitor == null)
            return;
        var islandMonitor = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var sample = ForegroundProbe.Read(hwnd, islandMonitor);
        if (!string.IsNullOrWhiteSpace(sample.ProcessName))
            ForeignProcess = sample.ProcessName;
        Settings.HideProcesses ??= new();
        // 前台矩形不再单独算全屏。最大化、普通窗口和壳层过渡窗都会在打开的那一下盖住屏幕边缘。
        bool raw = FullscreenProbe.Covers(islandMonitor);
        var now = DateTime.UtcNow;
        bool covers = _occlusion.Observe(raw, now);
        if (raw && !covers)
            ArmCoverConfirm();
        else
            DisarmCoverConfirm();
        bool hide = HidePolicy.IsOccluded(
            new HideSignals(Settings.Stealth, sample.HasForeignWindow, sample.OnIslandMonitor, covers, sample.ProcessName),
            Settings.HideProcesses);
        if (hide != _lastHide)
        {
            _lastHide = hide;
            Log.Info($"occlude {hide} covers {covers} raw {raw} on {sample.OnIslandMonitor} proc {sample.ProcessName}");
        }

        if (hide && (_deviceOpen || _director.CameraOpen || _director.Mode == IslandMode.Camera))
            ReleaseCamera(collapseUi: true);
        _director.SetOccluded(hide, DateTime.UtcNow);
        Nudge();
    }

    void OnClipboardInvite()
    {
        string text;
        try
        {
            if (!System.Windows.Clipboard.ContainsText())
                return;
            text = System.Windows.Clipboard.GetText();
        }
        catch
        {
            return;
        }

        if (!_translate.OfferClipboard(text))
            return;
        TranslateNotice.ShowInvite(_translate.PendingText ?? text);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        Nudge();
    }

    void ConfirmTranslation()
    {
        var request = _translate.Confirm(TranslatePolicy.Parse(Settings.TranslateDirection));
        if (request is null)
        {
            TranslateNotice.ShowError("没有可翻译的文字");
            _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
            Nudge();
            return;
        }

        var task = RunTranslationAsync(request.Value);
        _clipboardTasks.Add(task);
        _ = ObserveClipboardAsync(task);
    }

    async Task ObserveClipboardAsync(Task task)
    {
        try { await task; }
        finally { _clipboardTasks.Remove(task); }
    }

    async Task RunTranslationAsync(TranslateRequest request)
    {
        _translateCts?.Cancel();
        using var cts = new CancellationTokenSource();
        _translateCts = cts;
        var token = cts.Token;
        TranslateNotice.ShowBusy(request.Clipped);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        Nudge();
        try
        {
            Log.Info($"translate send {request.Text.Length} {request.Source}->{request.Target}");
            var result = await _translator.TranslateAsync(request, TranslateProviderSettings.Read(Settings), token);
            if (token.IsCancellationRequested || _shutdown)
                return;
            _translate.RememberResult(result);
            _director.ShowTranslationResult(result, DateTime.UtcNow);
            TranslateNotice.ShowResult(result);
            Nudge();
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception ex)
        {
            Log.Info("translate failed " + ex.GetType().Name);
            if (!token.IsCancellationRequested && !_shutdown)
            {
                TranslateNotice.ShowError(ex is InvalidOperationException ? ex.Message : "翻译没有完成。");
                _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
                Nudge();
            }
        }
        finally { if (ReferenceEquals(_translateCts, cts)) _translateCts = null; }
    }

    void PaintTranslationRecall()
    {
        if (!_director.IsShowingTranslation || _director.LastTranslation is not string text)
            return;
        if (TranslateNotice.IsShowing(text))
            return;
        TranslateNotice.ShowResult(text);
    }

    void CopyTranslation(string text)
    {
        if (string.IsNullOrEmpty(text))
            return;
        _translate.SuppressClipboardEcho();
        try
        {
            System.Windows.Clipboard.SetText(text);
        }
        catch (Exception ex)
        {
            _translate.CancelClipboardEcho();
            Log.Error("copy-translation", ex);
            return;
        }

        _director.MarkTranslationCopied();
        Nudge();
    }

    void DismissTranslation()
    {
        _translate.ForgetResult();
        _director.DismissTranslation(DateTime.UtcNow);
        RestoreForeignForeground();
        Nudge();
    }

    public void ShowStoredTranslation()
    {
        if (!_director.RevealTranslation(DateTime.UtcNow) || _director.LastTranslation is not string text)
        {
            ShowToast("翻译", "还没有译文");
            return;
        }

        TranslateNotice.ShowResult(text);
        Nudge();
    }

    public bool HasStoredTranslation => _director.HasTranslation;

    void OnTranslationMenuClosed()
    {
        if (_director.SelectionHold)
            return;
        if (!CursorOutsidePill())
            return;
        _director.PointerExited(DateTime.UtcNow);
        RestoreForeignForeground();
        if (!_renderLive)
            SyncLoops();
    }

    bool HitCaptionScroll()
    {
        if (!_director.LiveTranslateOpen || !LiveTranslateNotice.IsVisible)
            return false;
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        if (HitElement(LiveTranslateNotice.CloseTranslate, point))
            return false;
        if (LiveTranslateNotice.CancelDownload.IsVisible && HitElement(LiveTranslateNotice.CancelDownload, point))
            return false;
        return HitElement(LiveTranslateNotice.CaptionScroll, point);
    }

    DynamicIsland.Core.Translation.TranslationHit HitTranslation()
    {
        if (!TranslateNotice.ResultIsSelectable || !_director.IsShowingTranslation)
            return DynamicIsland.Core.Translation.TranslationHit.None;
        if (!NativeMethods.GetCursorPos(out var point))
            return DynamicIsland.Core.Translation.TranslationHit.None;
        if (HitElement(TranslateNotice.ResultBox, point))
            return DynamicIsland.Core.Translation.TranslationHit.ResultText;
        if (TranslateNotice.CopyButton.IsVisible && HitElement(TranslateNotice.CopyButton, point))
            return DynamicIsland.Core.Translation.TranslationHit.CopyControl;
        if (TranslateNotice.CloseButton.IsVisible && HitElement(TranslateNotice.CloseButton, point))
            return DynamicIsland.Core.Translation.TranslationHit.DismissControl;
        return DynamicIsland.Core.Translation.TranslationHit.None;
    }

    static bool HitElement(FrameworkElement element, NativeMethods.POINT point)
    {
        if (!element.IsVisible || element.ActualWidth < 1 || element.ActualHeight < 1)
            return false;
        try
        {
            var local = element.PointFromScreen(new Point(point.X, point.Y));
            return local.X >= 0 && local.Y >= 0 && local.X <= element.ActualWidth && local.Y <= element.ActualHeight;
        }
        catch
        {
            return false;
        }
    }

    bool CursorOutsidePill()
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        try
        {
            return !HitPill(PointFromScreen(new Point(point.X, point.Y)));
        }
        catch
        {
            return false;
        }
    }

    void RememberForeignForeground(IntPtr self)
    {
        var current = NativeMethods.GetForegroundWindow();
        if (current != IntPtr.Zero && current != self)
            _foreignForeground = current;
    }

    void RestoreForeignForegroundIfIdle()
    {
        if (_director.PointerInside || _director.SelectionHold || TranslateNotice.IsResultMenuOpen)
            return;
        RestoreForeignForeground();
    }

    void RestoreForeignForeground()
    {
        Focusable = false;
        TranslateNotice.BlurResult();
        var target = _foreignForeground;
        _foreignForeground = IntPtr.Zero;
        if (target == IntPtr.Zero)
            return;
        NativeMethods.SetForegroundWindow(target);
    }

    public void ToggleLiveTranslate()
    {
        if (_shutdown) return;
        if (LiveTranslateIsOpen)
        {
            StopLiveTranslate(collapseUi: true);
            _settingsWindow?.RefreshFromIsland();
            Nudge();
            return;
        }

        if (CameraIsOpen)
            ReleaseCamera(collapseUi: false);
        _ = StartLiveTranslateAsync();
    }

    async Task StartLiveTranslateAsync()
    {
        StopLiveTranslate(collapseUi: false);
        _director.SetLiveTranslate(true);
        _liveCaptions.Reset();
        LiveTranslateNotice.ClearSubtitle();
        LiveTranslateNotice.ShowStatus(LiveTranslateCopy.LoadingModel, working: true, progress: null, canCancel: false);
        Log.Info("live-translate start");
        _livePump.Start();
        _liveTranslate.Start(Settings.LiveSourceLanguage);
        Nudge();
        await Task.CompletedTask;
    }

    void StopLiveTranslate(bool collapseUi)
    {
        CancelLiveTranslations();
        _liveTranslate.Stop();
        if (_shutdown) return;
        _liveCaptions.Reset();
        LiveTranslateNotice.ClearSubtitle();
        if (collapseUi && (_director.LiveTranslateOpen || _director.Mode == IslandMode.LiveTranslate))
            _director.SetLiveTranslate(false);
        _settingsWindow?.RefreshFromIsland();
        Nudge();
    }

    void OnLiveTranslateStatus(LiveTranslateSnapshot snapshot)
    {
        if (_shutdown) return;
        if (snapshot.Phase == LiveTranslatePhase.Off && !_director.LiveTranslateOpen)
            return;
        if (snapshot.Phase == LiveTranslatePhase.Listening)
            _liveCaptions.MarkListening(DateTime.UtcNow);
        bool working = snapshot.Phase is LiveTranslatePhase.Downloading or LiveTranslatePhase.Loading
            or LiveTranslatePhase.Listening or LiveTranslatePhase.Recognizing;
        var message = snapshot.Message;
        if (snapshot.Phase == LiveTranslatePhase.Listening && _liveCaptions.HasPending)
            message = LiveTranslateCopy.Translating;
        LiveTranslateNotice.ShowStatus(message, working, snapshot.Progress, snapshot.CanCancel);
        if (!_director.LiveTranslateOpen && snapshot.Phase is not LiveTranslatePhase.Off)
            _director.SetLiveTranslate(true);
        Nudge();
    }

    void OnLiveTranslateTranscript(int utteranceId, string text, string? language, bool final)
    {
        if (_shutdown || !_director.LiveTranslateOpen) return;
        var edit = _liveCaptions.AcceptUtterance(utteranceId, text, DateTime.UtcNow, final,
            alreadyChinese: TranslatePolicy.LooksChinese(text));
        if (edit.Id == 0) return;
        LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
        if (!LiveTranslatePolicy.IsUsableTranscript(text)) { Log.Info($"live-translate skip unusable chars={text.Length}"); Nudge(); return; }
        string recognized = edit.Recognized;
        var plan = LiveTranslatePolicy.Plan(recognized, language,
            Settings.LiveSourceLanguage, Settings.LiveTargetLanguage);
        if (plan.Decision == LiveTranslateDecision.AlreadyChinese)
        {
            Log.Info($"live-translate skip chinese chars={recognized.Length}");
            _livePump.Remove(edit.Id);
            LiveTranslateNotice.ShowStatus(LiveTranslateCopy.AlreadyChinese, true, null, false); Nudge(); return;
        }
        if (plan.Request is not { } request) { Log.Info("live-translate skip no-request"); return; }
        if (!_liveCaptions.NeedsTranslation(edit.Id)) { Log.Info("live-translate skip already-translated"); Nudge(); return; }
        var api = TranslateProviderSettings.Read(Settings);
        if (!TranslateApiPolicy.IsReady(api))
        {
            Log.Info($"live-translate skip api-not-ready kind={api.Kind}");
            _liveCaptions.Fail(edit.Id);
            LiveTranslateNotice.ShowStatus(LiveTranslateCopy.ApiNotConfigured, true, null, false);
        }
        else
        {
            Log.Info($"live-translate enqueue chars={recognized.Length} kind={api.Kind}");
            _livePump.Enqueue(new(edit.Id, recognized, request with { Text = recognized, Clipped = false }, api));
            LiveTranslateNotice.ShowStatus(LiveTranslateCopy.Translating, true, null, false);
        }
        Nudge();
    }

    void CancelLiveTranslations() => _ = _livePump.StopAsync();

    async Task StartCameraAsync()
    {
        ReleaseCamera(collapseUi: false);
        StopLiveTranslate(collapseUi: false);
        _director.SetCamera(true);
        CameraNotice.ShowWaiting();
        Nudge();
        var error = await _camera.StartAsync();
        if (!_director.CameraOpen)
        {
            ReleaseCamera(collapseUi: false);
            return;
        }

        if (!string.IsNullOrEmpty(error) || !_camera.IsOpen)
        {
            _deviceOpen = false;
            CameraNotice.ShowError(string.IsNullOrEmpty(error) ? "打不开摄像头。" : error);
            _director.ShowCameraMessage(DateTime.UtcNow);
            Nudge();
            return;
        }

        _deviceOpen = true;
        CameraNotice.SetLive(true);
        Nudge();
    }

    void ReleaseCamera(bool collapseUi)
    {
        _deviceOpen = false;
        if (_camera.IsOpen)
            _camera.Release();
        CameraNotice.SetLive(false);
        if (collapseUi && (_director.CameraOpen || _director.Mode == IslandMode.Camera))
            _director.SetCamera(false);
    }

    void ArmDrag()
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return;
        Point local;
        try { local = PointFromScreen(new Point(point.X, point.Y)); }
        catch { return; }
        if (!HitPill(local))
            return;
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return;
        _dragArmed = true;
        _dragging = false;
        _pressCursor = point;
        _pressX = rect.Left;
        _pressY = rect.Top;
        StopThrow();
        _dragSamples.Clear();
        _dragClock.Restart();
        _dragSamples.Add(new ThrowMath.DragSample(point.X, point.Y, 0));
        // 拖得快时窗口跟不上指针，指针会跑出窗口，WM_MOUSEMOVE 就断了。
        // 抓住鼠标以后，移动和松手都还能送到这里。
        NativeMethods.SetCapture(hwnd);
        SyncLoops();
    }

    void MoveWhileDragging()
    {
        if (!_dragArmed || !NativeMethods.GetCursorPos(out var point))
            return;
        int dx = point.X - _pressCursor.X;
        int dy = point.Y - _pressCursor.Y;
        if (!_dragging && dx * dx + dy * dy < 36)
            return;
        _dragging = true;
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, _pressX + dx, _pressY + dy, 0, 0,
            NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        TrackDrag(point);
    }

    void TrackDrag(NativeMethods.POINT point)
    {
        double now = _dragClock.Elapsed.TotalSeconds;
        _dragSamples.Add(new ThrowMath.DragSample(point.X, point.Y, now));
        while (_dragSamples.Count > 2 && now - _dragSamples[0].Seconds > 0.35)
            _dragSamples.RemoveAt(0);
    }

    void FinishDrag()
    {
        bool dragged = _dragging;
        _dragArmed = false;
        _dragging = false;
        NativeMethods.ReleaseCapture();
        if (!dragged)
        {
            SyncLoops();
            if (NativeMethods.GetCursorPos(out var point))
            {
                try
                {
                    if (HitPill(PointFromScreen(new Point(point.X, point.Y))))
                    {
                        if (_director.Mode == IslandMode.Toast && _toastCard is { } card
                            && card.Launch.Kind != NotificationLaunchKind.None)
                        {
                            _ = OpenNotificationAsync(card);
                        }
                        else
                        {
                            _director.Click(DateTime.UtcNow);
                            Nudge();
                        }
                    }
                }
                catch
                {
                    // Ignore a hit-test during a DPI change.
                }
            }

            return;
        }

        _eatClick = true;
        if (NativeMethods.GetCursorPos(out var end))
            TrackDrag(end);
        var (vx, vy) = ThrowMath.Velocity(_dragSamples);
        if (ThrowMath.ShouldLaunch(vx, vy) && BeginThrow(vx, vy))
            return;
        SnapFromCursor();
    }

    void SnapFromCursor()
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return;
        if (PillHost.ActualWidth < 1 && NativeMethods.GetCursorPos(out var point))
        {
            SnapAt(point.X, point.Y);
            return;
        }

        var center = IslandCenter(rect);
        SnapAt(center.X, center.Y);
    }

    /// <summary>把胶囊中心所在的显示器找出来，吸附到最近的固定点。指针拖放和抛掷结束都走这里。</summary>
    void SnapAt(int cx, int cy)
    {
        var monitors = MonitorEnumerator.Enumerate();
        var monitor = monitors.FirstOrDefault(item => item.X <= cx && cx < item.X + item.Width && item.Y <= cy && cy < item.Y + item.Height)
            ?? monitors.FirstOrDefault(item => item.IsPrimary)
            ?? monitors.FirstOrDefault();
        if (monitor == null)
            return;
        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        var work = WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());
        int inset = (int)Math.Round(56 * (monitor.DpiX / 96.0));
        var anchor = SnapMath.Nearest(cx, cy, work, inset);
        Settings.Docks ??= new();
        DockStore.Remember(Settings.Docks, monitor.DeviceName, anchor);
        Settings.MonitorDeviceName = monitor.IsPrimary ? null : monitor.DeviceName;
        SettingsStore.Save(Settings);
        _dragging = false;

        var hwnd = new WindowInteropHelper(this).Handle;
        NativeMethods.RECT from = default;
        bool glide = hwnd != IntPtr.Zero && NativeMethods.GetWindowRect(hwnd, out from);
        _placed = default;
        Position();
        if (!glide || hwnd == IntPtr.Zero)
        {
            EvaluateHide();
            SyncLoops();
            return;
        }

        NativeMethods.GetWindowRect(hwnd, out var to);
        if (to.Left != from.Left || to.Top != from.Top)
        {
            // Position 已经直接放到目标位置，先挪回原处，再从那滑过去，免得瞬移。
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, from.Left, from.Top, 0, 0,
                NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
            BeginGlide(from.Left, from.Top, to.Left, to.Top);
        }

        EvaluateHide();
        SyncLoops();
    }

    (int X, int Y) IslandCenter(NativeMethods.RECT rect)
    {
        double dpi = Math.Max(0.5, CurrentDpi());
        double left = System.Windows.Controls.Canvas.GetLeft(PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(PillHost);
        if (double.IsNaN(left))
            left = 0;
        if (double.IsNaN(top))
            top = 0;
        if (PillHost.ActualWidth < 1 || PillHost.ActualHeight < 1)
            return ((rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2);
        return (
            rect.Left + (int)Math.Round((left + PillHost.ActualWidth / 2.0) * dpi),
            rect.Top + (int)Math.Round((top + PillHost.ActualHeight / 2.0) * dpi));
    }

    (double W, double H) PillHalfSize()
    {
        double dpi = Math.Max(0.5, CurrentDpi());
        double w = PillHost.ActualWidth * dpi;
        double h = PillHost.ActualHeight * dpi;
        return w < 1 || h < 1 ? (0, 0) : (w / 2.0, h / 2.0);
    }

    PixelRect? WorkAreaAt(int cx, int cy)
    {
        var monitors = MonitorEnumerator.Enumerate();
        var monitor = monitors.FirstOrDefault(item => item.X <= cx && cx < item.X + item.Width && item.Y <= cy && cy < item.Y + item.Height)
            ?? monitors.FirstOrDefault(item => item.IsPrimary)
            ?? monitors.FirstOrDefault();
        if (monitor == null)
            return null;
        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        return WorkAreaExcluded(monitorRect, reported);
    }

    static PixelRect WorkAreaExcluded(PixelRect monitorRect, PixelRect reported) =>
        WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());

    bool BeginThrow(double vx, double vy)
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return false;
        var center = IslandCenter(rect);
        var work = WorkAreaAt(center.X, center.Y);
        if (work == null)
            return false;
        var (halfW, halfH) = PillHalfSize();
        if (halfW <= 0 || halfH <= 0)
            return false;

        _throwWork = work.Value;
        _throwHalfW = halfW;
        _throwHalfH = halfH;
        _throwOffsetX = center.X - rect.Left;
        _throwOffsetY = center.Y - rect.Top;
        _throwBody = new ThrowMath.Body(
            ClampAxis(center.X, _throwWork.X + halfW, _throwWork.Right - halfW),
            ClampAxis(center.Y, _throwWork.Y + halfH, _throwWork.Bottom - halfH),
            vx,
            vy);
        _throwActive = true;
        SyncLoops();
        return true;
    }

    static double ClampAxis(double value, double min, double max) =>
        max < min ? (min + max) / 2.0 : Math.Clamp(value, min, max);

    void StepThrow(double dt)
    {
        _throwBody = ThrowMath.Step(_throwBody, dt, _throwWork, _throwHalfW, _throwHalfH);

        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd != IntPtr.Zero)
        {
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST,
                (int)Math.Round(_throwBody.X - _throwOffsetX),
                (int)Math.Round(_throwBody.Y - _throwOffsetY),
                0, 0, NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        }

        if (!ThrowMath.Settled(_throwBody))
            return;

        int cx = (int)Math.Round(_throwBody.X);
        int cy = (int)Math.Round(_throwBody.Y);
        StopThrow();
        SnapAt(cx, cy);
    }

    void StopThrow()
    {
        _throwActive = false;
        _gliding = false;
        SyncLoops();
    }

    /// <summary>
    /// 移动时每帧都要重新合成窗口，阴影和模糊是这里最贵的两项。
    /// 拖拽和滑行期间先摘掉，停稳后装回来；位图缓存让胶囊在移动时直接复用纹理。
    /// </summary>
    void ApplyMotionEffects(bool moving)
    {
        if (moving == _motionEffectsOff)
            return;
        _motionEffectsOff = moving;
        if (moving)
        {
            Pill.Effect = null;
            bool glass = AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass;
            Pill.CacheMode = glass ? null : _pillCache;
        }
        else
        {
            ApplySkin(AppearancePolicy.ParseSkin(Settings.IslandSkin));
            Pill.CacheMode = null;
        }
    }

    void BeginGlide(int fromX, int fromY, int toX, int toY)
    {
        _gliding = true;
        _glideFromX = fromX;
        _glideFromY = fromY;
        _glideToX = toX;
        _glideToY = toY;
        _glideElapsed = 0;
        SyncLoops();
    }

    void StepGlide(double dt)
    {
        _glideElapsed += dt;

        const double duration = 0.26;
        double t = Math.Clamp(_glideElapsed / duration, 0, 1);
        double eased = 1 - Math.Pow(1 - t, 3);

        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd != IntPtr.Zero)
        {
            int x = (int)Math.Round(_glideFromX + (_glideToX - _glideFromX) * eased);
            int y = (int)Math.Round(_glideFromY + (_glideToY - _glideFromY) * eased);
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, x, y, 0, 0,
                NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        }

        if (t < 1)
            return;

        _gliding = false;
        SyncLoops();
    }

    void SyncCaptureAffinity()
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
        {
            _refraction.AllowLiveInterior = false;
            return;
        }
        bool glass = !_shutdown && AppearancePolicy.ParseSkin(Settings.IslandSkin) == IslandSkin.Glass;
        bool enabled = GlassCaptureAffinity.TrySet(hwnd, glass);
        _refraction.AllowLiveInterior = enabled;
    }

    static void ApplyChrome(IntPtr hwnd)
    {
        long style = NativeMethods.GetWindowLongPtr(hwnd, NativeMethods.GWL_EXSTYLE).ToInt64();
        style |= NativeMethods.WS_EX_NOACTIVATE | NativeMethods.WS_EX_TOOLWINDOW | NativeMethods.WS_EX_TOPMOST;
        style &= ~NativeMethods.WS_EX_APPWINDOW;
        NativeMethods.SetWindowLongPtr(hwnd, NativeMethods.GWL_EXSTYLE, new IntPtr(style));
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0,
            NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_FRAMECHANGED);
    }

    void ReassertTopmost()
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0,
            NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
    }

    double CurrentDpi()
    {
        try { return VisualTreeHelper.GetDpi(this).DpiScaleX; }
        catch { return 1; }
    }

    void UpdateTooltip()
    {
        var now = _media.Current;
        _tray?.SetTooltip(now.IsOpen ? "灵动岛 · " + now.DisplayTitle : "灵动岛");
    }

    void SaveTimer()
    {
        var state = _timer.Export();
        state.Pinned = _timerPinned;
        Settings.Timer = state;
        SettingsStore.Save(Settings);
        _lastTimerSaveUtc = DateTime.UtcNow;
    }

    void MaybeSaveTimer(DateTime now)
    {
        if (!_timer.IsRunning || now - _lastTimerSaveUtc < TimeSpan.FromSeconds(15))
            return;
        SaveTimer();
    }

    sealed class AppSettingsHost
    {
        public AppSettingsHost(DynamicIsland.Core.Settings.AppSettings settings) => Settings = settings;
        public DynamicIsland.Core.Settings.AppSettings Settings { get; }
    }
}
