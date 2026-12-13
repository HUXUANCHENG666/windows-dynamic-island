using System.Diagnostics;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using DynamicIsland.Core.Ipc;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Notifications;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;
using DynamicIsland.Hosting;
using DynamicIsland.Native;
using DynamicIsland.Services;
using DynamicIsland.Shell.Coordinators;
using DynamicIsland.Visuals;
using Microsoft.Win32;

namespace DynamicIsland.Shell;

/// <summary>
/// 灵动岛顶层透明窗口外壳：负责 XAML 视觉树宿主、Win32 消息路由、渲染帧循环与子协调器装配。
/// 具体业务逻辑均委托给 <see cref="Coordinators"/> 下的独立协调器。
/// </summary>
public partial class IslandWindow : Window, IIslandShellActions
{
    readonly IslandServices _services;
    readonly IslandDirector _director = new();
    readonly IslandAnimator _animator = new();
    readonly IslandDragThrowCoordinator _drag;
    readonly IslandGlassMotionCoordinator _glass;
    readonly IslandVisibilityCoordinator _visibility;
    readonly IslandTranslationCoordinator _translation;
    readonly IslandFeatureCoordinator _features;

    SettingsWindow? _settingsWindow;
    DispatcherTimer? _slow;
    bool _shutdown;
    bool _renderLive;
    bool _slowLive;
    bool _trackingLeave;
    bool _inPulse;
    bool _clipboardHooked;
    double _resizeBaseW;
    double _resizeBaseH;
    long _quickMenuOpenedTick;
    DateTime _lastBlankClickUtc;
    Point _lastBlankClickScreen;
    bool _eatNextBlankUp;
    DateTime? _pendingTouchCollapseAt;
    int _frameCount;
    double _frameWindow;
    TimeSpan _lastRender;

    public AppSettings Settings => _services.Settings;
    internal PointerKind LastPointerKind { get; private set; } = PointerKind.Mouse;
    public string? ForeignProcess => _visibility.ForeignProcess;
    public bool CameraIsOpen => _features.CameraIsOpen;
    public bool LiveTranslateIsOpen => _translation.IsLiveTranslateOpen;
    public bool HasStoredTranslation => _translation.HasStoredTranslation;
    internal DockAnchor CurrentAnchor => _drag.Anchor;
    internal bool IsShuttingDown => _shutdown;
    internal bool EffectiveLowPower => _glass.EffectiveLowPower;
    public Geometry? HitGeometry { get; set; }
    public StreamGeometry? SlopGeometry { get; set; }

    public IslandWindow(AppSettings settings)
        : this(new IslandServices(settings, Dispatcher.CurrentDispatcher))
    {
    }

    internal IslandWindow(IslandServices services)
    {
        _services = services;
        var settings = services.Settings;
        InitializeComponent();

        _drag = new IslandDragThrowCoordinator(this, settings, _director, _animator);
        _glass = new IslandGlassMotionCoordinator(this, settings, _director, _animator, _drag);
        _visibility = new IslandVisibilityCoordinator(this, settings, _director, services.FullscreenWatcher);
        _translation = new IslandTranslationCoordinator(this, settings, _director, services.Translator, services.LiveTranslate);
        _features = new IslandFeatureCoordinator(this, services, _director);

        _animator.Scale = AppearancePolicy.DefaultScale;
        _animator.LiveTranslateWidth = settings.LiveTranslateWidth;
        _animator.LiveTranslateHeight = settings.LiveTranslateHeight;
        _animator.IdleStyle = AppearancePolicy.ParseIdleCapsule(settings.IdleCapsuleStyle);
        CompactIdle.SetStyle(_animator.IdleStyle);
        var startupHost = IslandMetrics.HostDip(IslandOrientation.Horizontal, AppearancePolicy.DefaultScale, settings.LiveTranslateWidth, settings.LiveTranslateHeight);
        Width = startupHost.Width;
        Height = startupHost.Height;
        FontFamily = new FontFamily(IslandFonts.Ui);

        _glass.InitializeVisuals();

        if (settings.Stealth)
            _director.SetOccluded(true, DateTime.UtcNow);
        _animator.PlayIntro();
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _drag.Orientation);

        PreviewMouseLeftButtonUp += (_, e) =>
        {
            if (_drag.ConsumePreviewMouseUp())
                e.Handled = true;
        };
        PreviewDragEnter += OnFilesDragEnterOrOver;
        PreviewDragOver += OnFilesDragEnterOrOver;
        PreviewDragLeave += (_, e) =>
        {
            if (_director.FileDragHover)
                _features.OnFileDragHover(false);
        };
        PreviewDrop += (_, e) =>
        {
            if (e.Data.GetDataPresent(DataFormats.FileDrop) && e.Data.GetData(DataFormats.FileDrop) is string[] files && files.Length > 0)
            {
                e.Handled = true;
                _features.OnFilesDropped(files);
            }
            else if (_director.FileDragHover)
            {
                _features.OnFileDragHover(false);
            }
        };
        _translation.WireViews();
        _features.WireServicesAndViews();
        LiveTranslateNotice.ResizeStarted += () =>
        {
            _resizeBaseW = Settings.LiveTranslateWidth;
            _resizeBaseH = Settings.LiveTranslateHeight;
        };
        LiveTranslateNotice.ResizeDelta += (dx, dy) =>
        {
            bool centered = _drag.Anchor is DockAnchor.TopCenter or DockAnchor.BottomCenter;
            double nextW = _resizeBaseW + (centered ? dx * 2 : dx);
            double nextH = _resizeBaseH + dy;
            SetLiveTranslateSize(nextW, nextH, save: false);
        };
        LiveTranslateNotice.ResizeCompleted += () =>
        {
            SettingsStore.Save(Settings);
            RefreshSettingsIfOpen();
        };

        Opacity = 0;
        Left = SystemParameters.VirtualScreenLeft + Math.Max(0, (SystemParameters.PrimaryScreenWidth - Width) / 2);
        Top = SystemParameters.VirtualScreenTop;
    }

    public async Task StartServicesAsync()
    {
        await _services.StartCoreAsync();
        if (Settings.NotificationCenter)
        {
            try { await _features.EnableNotificationCenterAsync(prompt: false); }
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
                if (_director.ShowAsDot)
                    _features.OpenQuickMenu(fromTouch: false);
                else
                    _director.Click(DateTime.UtcNow);
                Nudge();
                break;
        }
    }

    public void TrayClick() { _director.TrayClick(DateTime.UtcNow); Nudge(); }
    public void OpenQuickMenu() => _features.OpenQuickMenu(fromTouch: false);
    internal void MarkQuickMenuOpened() => _quickMenuOpenedTick = Environment.TickCount64;

    internal void RestoreForegroundAfterMenu()
    {
        QuickMenuCard.ClearInputFocus();
        Focusable = false;
        Dispatcher.BeginInvoke(_translation.RestoreForeignForegroundIfIdle, DispatcherPriority.ApplicationIdle);
    }
    public void ShowToast(string title, string body, TimeSpan? hold = null) => _features.ShowToast(title, body, hold);
    public void ToggleNotificationCenter() => _features.ToggleNotificationCenter();
    public void OpenStopwatch() => _features.OpenStopwatch();
    public void OpenCountdown(int minutes) => _features.OpenCountdown(minutes);
    internal void SetDockAnchor(DockAnchor anchor) => _drag.SetDockAnchor(anchor);
    public void SelectMonitor(string? deviceName) => _drag.SelectMonitor(deviceName);
    public void ToggleStealth() => _visibility.ToggleStealth();
    public void ToggleListedProcess(string? process) => _visibility.ToggleListedProcess(process);
    public void RefreshHideList() => _visibility.EvaluateHide();
    internal void EvaluateHide() => _visibility.EvaluateHide();
    public void TranslateClipboard() => _translation.TranslateClipboard();
    public void ShowStoredTranslation() => _translation.ShowStoredTranslation();
    public void SetLiveLanguages(string source, string target) => _translation.SetLiveLanguages(source, target);
    public void SetTranslateDirection(TranslateDirection direction) => _translation.SetTranslateDirection(direction);
    internal void SetTranslateProviders(TranslateApiOptions active, IReadOnlyList<TranslateApiOptions> profiles) =>
        _translation.SetTranslateProviders(active, profiles);
    public void SetTranslateApi(TranslateApiKind kind, string? url, string? model, string? key) =>
        _translation.SetTranslateApi(kind, url, model, key);
    public void ToggleLiveTranslate() => _translation.ToggleLiveTranslate();
    internal void StopLiveTranslate(bool collapseUi) => _translation.StopLiveTranslate(collapseUi);
    public void ToggleCamera() => _features.ToggleCamera();
    internal void ReleaseCamera(bool collapseUi) => _features.ReleaseCamera(collapseUi);
    internal void DecorateGlass(Geometry geometry, double width, double height, double radius) =>
        _glass.DecorateGlass(geometry, width, height, radius);
    internal void UpdateTooltip() { }

    public void SetIslandScale(double scale)
    {
        scale = AppearancePolicy.ClampScale(scale);
        Settings.IslandScale = scale;
        SettingsStore.Save(Settings);
        _animator.Scale = scale;
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _drag.Orientation);
        _drag.Position();
        Nudge();
    }

    public void SetLiveTranslateSize(double width, double height, bool save = true)
    {
        width = AppearancePolicy.ClampLiveTranslateWidth(width);
        height = AppearancePolicy.ClampLiveTranslateHeight(height);
        bool changed = Math.Abs(Settings.LiveTranslateWidth - width) > 0.1
            || Math.Abs(Settings.LiveTranslateHeight - height) > 0.1;
        Settings.LiveTranslateWidth = width;
        Settings.LiveTranslateHeight = height;
        if (save)
            SettingsStore.Save(Settings);
        if (!changed && save)
            return;
        _animator.LiveTranslateWidth = width;
        _animator.LiveTranslateHeight = height;
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _drag.Orientation);
        _drag.Position();
        Nudge();
    }

    public void SetIslandSkin(IslandSkin skin)
    {
        Settings.IslandSkin = AppearancePolicy.ToSetting(skin);
        SettingsStore.Save(Settings);
        _glass.ApplySkin(skin);
        Nudge();
    }

    public void SetPerformanceProfile(PerformanceProfile profile)
    {
        Settings.PerformanceMode = AppearancePolicy.ToSetting(profile);
        SettingsStore.Save(Settings);
        _glass.ApplyPerformanceProfile(profile);
        SyncLoops();
        Nudge();
    }

    public void SetIdleCapsuleStyle(IdleCapsuleStyle style)
    {
        Settings.IdleCapsuleStyle = AppearancePolicy.ToSetting(style);
        SettingsStore.Save(Settings);
        _animator.IdleStyle = style;
        CompactIdle.SetStyle(style);
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _drag.Orientation);
        Nudge();
    }

    public void SetVisualGlows(bool ambientGlow, bool edgeGlow)
    {
        Settings.ShowAmbientGlow = ambientGlow;
        Settings.ShowEdgeGlow = edgeGlow;
        SettingsStore.Save(Settings);
        SyncLoops();
        Nudge();
    }

    public void OpenShelf() => _features.OpenShelf();
    public void OpenClipboardHistory() => _features.OpenClipboardHistory();
    internal void RecordClipboardHistory(string text) => _features.RecordClipboardText(text);
    internal void SuppressTranslationClipboardEcho() => _translation.SuppressClipboardEcho();
    internal void TranslateTextDirectly(string text) => _translation.TranslateTextDirectly(text);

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

    internal void RefreshSettingsIfOpen() => _settingsWindow?.RefreshFromIsland();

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

    public void ExitApp()
    {
        _features.SaveTimer();
        _features.ReleaseCamera(collapseUi: false);
        _translation.StopLiveTranslate(collapseUi: false);
        Close();
    }

    public bool HitPill(Point windowPoint)
    {
        double left = System.Windows.Controls.Canvas.GetLeft(PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(PillHost);
        if (double.IsNaN(left)) left = 0;
        if (double.IsNaN(top)) top = 0;
        var (x, y) = _glass.UnscalePillPoint(windowPoint.X - left, windowPoint.Y - top);
        if (HitGeometry != null && HitGeometry.FillContains(new Point(x, y)))
            return true;
        if (SlopGeometry != null && SlopGeometry.FillContains(new Point(x + IslandMetrics.HitSlop, y + IslandMetrics.HitSlop)))
            return true;
        return false;
    }

    internal bool CursorOutsidePill() => !CursorOnPill();

    internal double CurrentDpi()
    {
        try { return VisualTreeHelper.GetDpi(this).DpiScaleX; }
        catch { return 1; }
    }

    internal void ApplyOrientation(bool vertical)
    {
        CompactIdle.SetVertical(vertical);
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
        ShelfCard.SetVertical(vertical);
        ClipboardCard.SetVertical(vertical);
        QuickMenuCard.SetVertical(vertical);
    }

    internal void Nudge()
    {
        if (_shutdown || _renderLive || _inPulse)
            return;
        Pulse(1.0 / 60.0);
    }

    internal void EnsureLoopsSynced()
    {
        if (!_renderLive)
            SyncLoops();
    }

    internal void SyncLoops()
    {
        if (_shutdown)
            return;
        bool waveform = _director.Mode == IslandMode.Media && _features.IsMediaPlaying;
        bool clock = _director.Mode == IslandMode.Idle && _director.Expanded;
        bool transitioning = !_animator.IsSettled;
        bool expanded = _director.Expanded && !_director.ShowAsDot;
        bool motion = _drag.IsMoving || !_glass.IsBounceSettled || _glass.IsGlassRippleActive || _glass.IsGlowAnimating;
        bool glass = _glass.IsGlassActive;
        // 核显/节能模式下静置态不再锁死 60-174Hz 渲染循环，交给 80ms 节流周期刷新。
        bool glassHighRate = glass && !_glass.EffectiveLowPower;
        bool animate = glassHighRate || motion || EffectsPolicy.UseHighFrameRate(expanded, transitioning, waveform);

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

        bool slow = _director.HasScheduledWork || _director.QuickMenuOpen || _director.TouchSession || _drag.IsDragArmed
            || _pendingTouchCollapseAt != null
            || _features.IsTimerRunning || waveform || clock || _director.Mode == IslandMode.Timer || glass;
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

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        var source = (HwndSource)PresentationSource.FromVisual(this)!;
        source.AddHook(WndProc);
        _glass.SyncCaptureAffinity();
        _drag.Position();
        _clipboardHooked = NativeMethods.AddClipboardFormatListener(source.Handle);
        _visibility.OnSourceInitialized(source.Handle);
        SystemEvents.DisplaySettingsChanged += OnDisplayChanged;
        _renderLive = true;
        CompositionTarget.Rendering += OnRendering;
    }

    protected override void OnContentRendered(EventArgs e)
    {
        base.OnContentRendered(e);
        _features.OnContentRendered();
    }

    protected override void OnDpiChanged(DpiScale oldDpi, DpiScale newDpi)
    {
        base.OnDpiChanged(oldDpi, newDpi);
        _drag.Position();
        bool transitioning = !_animator.IsSettled;
        _animator.Apply(this, newDpi.DpiScaleX, _drag.Anchor, EffectsPolicy.AllowBlur(_director.Expanded && !_director.ShowAsDot, transitioning));
    }

    protected override async void OnClosed(EventArgs e)
    {
        _shutdown = true;
        _glass.SyncCaptureAffinity();
        _features.SaveTimer();
        _renderLive = false;
        CompositionTarget.Rendering -= OnRendering;
        _slow?.Stop();
        _visibility.StopTimers();
        if (_settingsWindow != null) { _settingsWindow.IsEnabled = false; _settingsWindow.Close(); }
        SystemEvents.DisplaySettingsChanged -= OnDisplayChanged;
        _translation.CancelPending();
        _features.ReleaseCamera(collapseUi: false);
        _translation.StopLiveTranslate(collapseUi: false);
        try
        {
            await Task.WhenAll(_services.DisposeAsync().AsTask(), _translation.DrainAsync(), _glass.DisposeAsync().AsTask());
        }
        catch (Exception ex) { Log.Info($"shutdown drain fault type={ex.GetType().Name}"); }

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

    void OnDisplayChanged(object? sender, EventArgs e) => Dispatcher.BeginInvoke(_drag.Position);

    void OnRendering(object? sender, EventArgs e)
    {
        if (!_renderLive || e is not RenderingEventArgs args || args.RenderingTime == _lastRender)
            return;
        double dt = _lastRender == TimeSpan.Zero ? 1.0 / 60.0 : (args.RenderingTime - _lastRender).TotalSeconds;
        _lastRender = args.RenderingTime;
        Pulse(dt);

        _frameCount++;
        _frameWindow += dt;
        if (_frameWindow >= 1.0)
        {
            if (_glass.IsMotionEffectsOff)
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
        if (_shutdown || _inPulse)
            return;
        _inPulse = true;
        try { PulseCore(dt); }
        finally { _inPulse = false; }
    }

    void PulseCore(double dt)
    {
        bool moving = _drag.IsMoving;
        _glass.ApplyMotionEffects(moving);
        _drag.StepMotion(dt);
        _drag.CheckLongPress(() => _features.OpenQuickMenu(fromTouch: LastPointerKind == PointerKind.Touch));

        CheckPointer();
        var now = DateTime.UtcNow;
        if (_pendingTouchCollapseAt is DateTime collapseDue && now >= collapseDue)
        {
            _pendingTouchCollapseAt = null;
            if (_director.TouchSession && _director.Expanded && _director.Mode is IslandMode.Idle or IslandMode.Media or IslandMode.Timer)
                _director.CollapseNow(now);
        }
        _director.Tick(now);
        _translation.PaintTranslationRecall();

        bool transitioning = !_animator.IsSettled;
        bool allowBlur = !moving && EffectsPolicy.AllowBlur(_director.Expanded && !_director.ShowAsDot, transitioning);
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, _drag.Orientation);
        _animator.Step(dt);
        _animator.Apply(this, CurrentDpi(), _drag.Anchor, allowBlur);
        _glass.StepLiquidMotion(dt, moving);
        _glass.StepExpressiveVisuals(dt, _features.IsMediaOpen, _features.MediaAccent, _features.CurrentEdgeGlow(now), moving);
        _features.Tick(now, dt, _drag.IsDragging || _drag.IsDragArmed);
        SyncLoops();
    }

    bool CursorOnPill()
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        try { return HitPill(PointFromScreen(new Point(point.X, point.Y))); }
        catch { return false; }
    }

    void CheckPointer()
    {
        if (_drag.IsDragging || _drag.IsDragArmed || _director.SelectionHold || TranslateNotice.IsResultMenuOpen)
            return;

        if (_director.QuickMenuOpen)
        {
            if (QuickMenuCard.IsDialogOpen)
                return;
            long openAge = Environment.TickCount64 - _quickMenuOpenedTick;
            if (openAge >= 260)
            {
                bool escDown = (NativeMethods.GetAsyncKeyState(NativeMethods.VK_ESCAPE) & 0x8000) != 0;
                bool mouseDown = (NativeMethods.GetAsyncKeyState(NativeMethods.VK_LBUTTON) & 0x8000) != 0
                    || (NativeMethods.GetAsyncKeyState(NativeMethods.VK_RBUTTON) & 0x8000) != 0;
                if (escDown || (mouseDown && !CursorOnPill()))
                {
                    _director.SetQuickMenu(false, collapse: true);
                    RestoreForegroundAfterMenu();
                    Nudge();
                    return;
                }
            }
        }

        if (_director.TouchSession && _director.Expanded && !_director.CameraSession && !_director.LiveTranslateSession
            && !_director.ShelfSession && !_director.QuickMenuOpen && !CursorOnPill())
        {
            _director.CollapseNow(DateTime.UtcNow);
            Nudge();
            return;
        }

        if (!_director.PointerInside || !NativeMethods.GetCursorPos(out var point))
            return;
        try
        {
            if (!HitPill(PointFromScreen(new Point(point.X, point.Y))))
                _director.PointerExited(DateTime.UtcNow);
        }
        catch { /* The window can be between DPI changes for a frame. */ }
    }

    IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        switch (msg)
        {
            case NativeMethods.WM_APP_CHECKHIDE:
                _visibility.OnCheckHideMessage();
                handled = true;
                break;
            case NativeMethods.WM_CLIPBOARDUPDATE:
                _translation.OnClipboardInvite();
                handled = true;
                break;
            case NativeMethods.WM_LBUTTONDOWN:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
                _eatNextBlankUp = false;
                var press = _translation.HitTranslation();
                bool blockDrag = HitInteractiveCardControl();
                if (press == TranslationHit.ResultText || _translation.HitCaptionScroll())
                    _director.SetTranslationSelection(true);
                if (!blockDrag && TranslationGesture.ShouldArmDrag(press, _director.SelectionHold))
                {
                    bool allowLongPress = _director.Mode != IslandMode.QuickMenu
                        && !_director.LiveTranslateOpen
                        && !_director.CameraOpen;
                    _drag.ArmDrag(LastPointerKind, allowLongPress);
                }
                break;
            case NativeMethods.WM_LBUTTONDBLCLK:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
                if (CursorOnPill() && !HitInteractiveCardControl() && _director.CanToggleHomeView)
                {
                    _drag.CancelArm();
                    _pendingTouchCollapseAt = null;
                    _lastBlankClickUtc = default;
                    _eatNextBlankUp = true;
                    _director.ToggleHomeView();
                    Nudge();
                    handled = true;
                }
                break;
            case NativeMethods.WM_RBUTTONDOWN:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
                if (CursorOnPill() && _translation.HitTranslation() != TranslationHit.ResultText)
                {
                    _drag.CancelArm();
                    handled = true;
                }
                break;
            case NativeMethods.WM_RBUTTONUP:
            case NativeMethods.WM_CONTEXTMENU:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
                if (CursorOnPill() && _translation.HitTranslation() != TranslationHit.ResultText)
                {
                    _drag.CancelArm();
                    if (msg == NativeMethods.WM_RBUTTONUP)
                        _features.ToggleQuickMenu(fromTouch: LastPointerKind == PointerKind.Touch);
                    handled = true;
                }
                break;
            case NativeMethods.WM_MOUSEWHEEL:
                int wheelDelta = NativeMethods.SignedHigh(wParam);
                if (_translation.HitCaptionScroll())
                {
                    LiveTranslateNotice.TryWheel(wheelDelta);
                    handled = true;
                }
                else if (_director.Mode == IslandMode.QuickMenu && NativeMethods.GetCursorPos(out var qp) && QuickMenuCard.IsInteractiveHit(new Point(qp.X, qp.Y)))
                {
                    QuickMenuCard.TryWheel(wheelDelta);
                    handled = true;
                }
                else if (_director.Mode == IslandMode.Shelf && NativeMethods.GetCursorPos(out var sp) && ShelfCard.IsInteractiveHit(new Point(sp.X, sp.Y)))
                {
                    ShelfCard.TryWheel(wheelDelta);
                    handled = true;
                }
                else if (_director.Mode == IslandMode.ClipboardHistory && NativeMethods.GetCursorPos(out var cp) && ClipboardCard.IsScrollHit(new Point(cp.X, cp.Y)))
                {
                    ClipboardCard.TryWheel(wheelDelta);
                    handled = true;
                }
                else if (_director.Mode == IslandMode.Media && _director.Expanded && _services.Media.Current.SessionCount > 1)
                {
                    // 展开媒体多会话时交由 ExpandedMediaView 切换会话。
                }
                else if (CursorOnPill())
                {
                    // 悬停在岛上直接滚动滚轮调节系统音量。
                    _services.Volume.StepVolume(wheelDelta > 0 ? 1 : -1);
                    handled = true;
                }
                break;
            case NativeMethods.WM_LBUTTONUP:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
                if (_eatNextBlankUp)
                {
                    _eatNextBlankUp = false;
                    _drag.CancelArm();
                    handled = true;
                    break;
                }
                bool selecting = _director.SelectionHold;
                if (selecting)
                    _director.SetTranslationSelection(false);
                bool isTouchUp = LastPointerKind == PointerKind.Touch;
                _drag.FinishDrag(
                    () =>
                    {
                        if (HitInteractiveCardControl())
                            return;
                        if (!_features.TryOpenActiveToast())
                        {
                            var clickNow = DateTime.UtcNow;
                            bool hasPt = NativeMethods.GetCursorPos(out var upPt);
                            if (_director.CanToggleHomeView && hasPt
                                && TouchPolicy.IsDoubleClick(_lastBlankClickUtc, _lastBlankClickScreen.X, _lastBlankClickScreen.Y, clickNow, upPt.X, upPt.Y, CurrentDpi()))
                            {
                                _pendingTouchCollapseAt = null;
                                _lastBlankClickUtc = default;
                                _director.ToggleHomeView();
                                Nudge();
                                return;
                            }

                            if (hasPt)
                            {
                                _lastBlankClickUtc = clickNow;
                                _lastBlankClickScreen = new Point(upPt.X, upPt.Y);
                            }

                            if (_director.ShowAsDot)
                            {
                                _pendingTouchCollapseAt = null;
                                _features.OpenQuickMenu(fromTouch: isTouchUp);
                            }
                            else if (isTouchUp)
                            {
                                if (_director.CanToggleHomeView)
                                    _pendingTouchCollapseAt = clickNow + TouchPolicy.TouchDoubleTapWait;
                                else
                                {
                                    _pendingTouchCollapseAt = null;
                                    _director.Tap(clickNow);
                                }
                            }
                            else
                            {
                                _pendingTouchCollapseAt = null;
                                _director.Click(clickNow);
                            }
                            Nudge();
                        }
                    },
                    swipe =>
                    {
                        _pendingTouchCollapseAt = null;
                        _lastBlankClickUtc = default;
                        if (swipe == TouchSwipeAction.Collapse)
                            _director.CollapseNow(DateTime.UtcNow);
                        else
                            _features.HandleMediaSwipe(swipe);
                        Nudge();
                    });
                if (selecting && CursorOutsidePill())
                {
                    _director.PointerExited(DateTime.UtcNow);
                    Dispatcher.BeginInvoke(_translation.RestoreForeignForegroundIfIdle, DispatcherPriority.ApplicationIdle);
                    EnsureLoopsSynced();
                }
                break;
            case NativeMethods.WM_CAPTURECHANGED:
                if (_drag.IsDragArmed)
                {
                    _drag.FinishDrag(() => { });
                    handled = true;
                }
                break;
            case NativeMethods.WM_MOUSEACTIVATE:
                handled = true;
                if (TranslationGesture.AllowsFocusForSelection(_translation.HitTranslation())
                    || (_director.Mode == IslandMode.QuickMenu && NativeMethods.GetCursorPos(out var actPt) && QuickMenuCard.IsTextInputHit(new Point(actPt.X, actPt.Y))))
                {
                    _translation.RememberForeignForeground(hwnd);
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
                catch { return (IntPtr)NativeMethods.HTCLIENT; }
            case NativeMethods.WM_MOUSEMOVE:
                LastPointerKind = TouchPolicy.ClassifyExtraInfo(NativeMethods.GetMessageExtraInfo().ToInt64());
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
                if (LastPointerKind != PointerKind.Touch)
                {
                    if (CursorOnPill())
                        _director.PointerEntered(DateTime.UtcNow);
                    else if (!_drag.IsDragging && !_drag.IsDragArmed && !_director.SelectionHold && !TranslateNotice.IsResultMenuOpen)
                        _director.PointerExited(DateTime.UtcNow);
                }
                _drag.MoveWhileDragging();
                EnsureLoopsSynced();
                break;
            case NativeMethods.WM_MOUSELEAVE:
                _trackingLeave = false;
                if (_drag.IsDragging || _drag.IsDragArmed || _director.SelectionHold || TranslateNotice.IsResultMenuOpen)
                    break;
                _director.PointerExited(DateTime.UtcNow);
                Dispatcher.BeginInvoke(_translation.RestoreForeignForegroundIfIdle, DispatcherPriority.ApplicationIdle);
                EnsureLoopsSynced();
                break;
        }
        return IntPtr.Zero;
    }

    void OnFilesDragEnterOrOver(object sender, DragEventArgs e)
    {
        if (e.Data.GetDataPresent(DataFormats.FileDrop))
        {
            e.Effects = DragDropEffects.Copy;
            e.Handled = true;
            if (!_director.FileDragHover)
                _features.OnFileDragHover(true);
        }
        else
        {
            e.Effects = DragDropEffects.None;
        }
    }

    bool HitInteractiveCardControl()
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        var screenPt = new Point(point.X, point.Y);
        if (_director.Mode == IslandMode.Idle && _director.Expanded && ExpandedIdle.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.Media && _director.Expanded && ExpandedMedia.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.Timer && _director.Expanded && ExpandedTimer.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.LiveTranslate && LiveTranslateNotice.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.QuickMenu && QuickMenuCard.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.Shelf && ShelfCard.IsInteractiveHit(screenPt))
            return true;
        if (_director.Mode == IslandMode.ClipboardHistory && ClipboardCard.IsScrollHit(screenPt))
            return true;
        return false;
    }
}
