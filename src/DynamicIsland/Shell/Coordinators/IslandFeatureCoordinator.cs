using System.Collections.Specialized;
using System.IO;
using DynamicIsland.Core.Camera;
using DynamicIsland.Core.Clipboard;
using DynamicIsland.Core.Formatting;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Media;
using DynamicIsland.Core.Notifications;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Shelf;
using DynamicIsland.Core.SystemState;
using DynamicIsland.Core.Timer;
using DynamicIsland.Hosting;
using DynamicIsland.Services;

namespace DynamicIsland.Shell.Coordinators;

/// <summary>
/// 协调媒体控制、计时器、通知中心、音量/电池提示、摄像头、系统监控、文件暂存托盘与剪贴板历史。
/// </summary>
internal sealed class IslandFeatureCoordinator
{
    readonly IslandWindow _window;
    readonly IslandServices _services;
    readonly IslandDirector _director;
    readonly IslandTimer _timer = new();
    readonly TimelineEstimator _timeline = new();
    readonly ShelfStore _shelf = new();
    readonly ClipboardHistoryStore _clipboardHistory = new();

    NotificationCard? _toastCard;
    IslandMode _trackedMode = IslandMode.Idle;
    bool _timerPinned;
    bool _announceFinish;
    bool _deviceOpen;
    double _wavePhase;
    DateTime _lastTimerSaveUtc;
    DateTime _chargingPulseUntil;
    bool _lowBattery;

    public bool CameraIsOpen => _deviceOpen || _director.CameraOpen || _director.Mode == IslandMode.Camera;
    public bool IsTimerRunning => _timer.IsRunning;
    public bool IsFocusCountdownRunning => _timer.IsRunning && _timer.Mode == TimerMode.Countdown;
    public bool IsMediaPlaying => _services.Media.Current.IsPlaying;
    public bool IsMediaOpen => _services.Media.Current.IsOpen;
    public RgbColor MediaAccent => _services.Media.Current.Accent;
    public EdgeGlowKind CurrentEdgeGlow(DateTime now) => GlowPolicy.Choose(
        fileDragHover: _director.FileDragHover,
        liveTranslateOpen: _director.LiveTranslateOpen,
        chargingPulse: now < _chargingPulseUntil,
        lowBattery: _lowBattery,
        focusTimerRunning: IsFocusCountdownRunning,
        mediaPlaying: IsMediaPlaying && _director.Mode == IslandMode.Media);

    public string TooltipText => _services.Media.Current.IsOpen
        ? "灵动岛 · " + _services.Media.Current.DisplayTitle
        : "灵动岛";

    public IslandFeatureCoordinator(
        IslandWindow window,
        IslandServices services,
        IslandDirector director)
    {
        _window = window;
        _services = services;
        _director = director;

        var settings = services.Settings;
        _announceFinish = _timer.Import(settings.Timer, DateTime.UtcNow);
        _timerPinned = settings.Timer.Pinned || _timer.IsRunning || _timer.IsCompleted;
        _director.SetAmbient(AmbientPolicy.Choose(false, false, _timerPinned));
    }

    public void WireServicesAndViews()
    {
        _services.Camera.Frame += (pixels, width, height) => _window.CameraNotice.SetFrame(pixels, width, height);
        _services.Notifications.Arrived += (_, card) => ShowIncoming(card);
        _services.Notifications.AccessLost += (_, access) => ExplainNotificationAccess(access, openSettings: false);
        _services.Media.Changed += (_, _) => OnMedia();
        _services.Media.Unsupported += (_, _) => ShowToast("媒体控制", "这个应用不支持上一首或下一首");
        _services.Volume.Changed += (_, reading) =>
        {
            _window.VolumeNotice.SetVolume(reading);
            _director.PushNotice(IslandMode.Volume, DateTime.UtcNow);
            _window.Nudge();
        };
        _services.Power.Announced += (_, announcement) =>
        {
            if (announcement.Charging)
            {
                _chargingPulseUntil = DateTime.UtcNow + TimeSpan.FromSeconds(5);
                _lowBattery = false;
            }
            else
            {
                _chargingPulseUntil = default;
                _lowBattery = announcement.Percent >= 0 && announcement.Percent <= 15;
            }
            _window.BatteryNotice.SetBattery(announcement);
            _director.PushNotice(IslandMode.Battery, DateTime.UtcNow);
            _window.Nudge();
        };
        _services.SystemMonitor.Updated += (_, stats) =>
        {
            _window.ExpandedIdle.SetSystemStats(stats);
            _window.CompactIdle.Update(DateTime.Now, stats);
        };

        _window.ExpandedMedia.PreviousSessionClicked += (_, _) => _services.Media.SelectRelative(-1);
        _window.ExpandedMedia.NextSessionClicked += (_, _) => _services.Media.SelectRelative(1);
        _window.ExpandedMedia.PlayPauseClicked += (_, _) =>
        {
            _services.Media.OptimisticToggle();
            _window.ExpandedMedia.Apply(_services.Media.Current);
            _ = _services.Media.ToggleAsync();
        };
        _window.ExpandedMedia.NextClicked += (_, _) => _ = _services.Media.NextAsync();
        _window.ExpandedMedia.PreviousClicked += (_, _) => _ = _services.Media.PreviousAsync();
        _window.ExpandedMedia.SeekRequested += (_, pos) => _ = _services.Media.SeekAsync(pos);

        _window.ExpandedIdle.StopwatchRequested += (_, _) => OpenStopwatch();
        _window.ExpandedIdle.FocusRequested += (_, _) => OpenCountdown(25);
        _window.ExpandedIdle.CameraRequested += (_, _) => ToggleCamera();
        _window.ExpandedIdle.LiveTranslateRequested += (_, _) => _window.ToggleLiveTranslate();
        _window.ExpandedIdle.ShelfRequested += (_, _) => OpenShelf();
        _window.ExpandedIdle.ClipboardHistoryRequested += (_, _) => OpenClipboardHistory();
        _window.ExpandedIdle.MenuRequested += (_, _) => OpenQuickMenu(fromTouch: _window.LastPointerKind == PointerKind.Touch);

        _window.QuickMenuCard.CloseRequested += (_, _) => { _director.SetQuickMenu(false, collapse: true); _window.Nudge(); };
        _window.QuickMenuCard.SkinSelected += (_, skin) => { _window.SetIslandSkin(skin); RefreshQuickMenuUi(); };
        _window.QuickMenuCard.StealthToggled += (_, _) => { _window.ToggleStealth(); RefreshQuickMenuUi(); };
        _window.QuickMenuCard.StartupToggled += (_, _) =>
        {
            try { StartupRegistration.SetEnabled(!StartupRegistration.IsEnabled()); }
            catch (Exception ex) { Log.Error("startup", ex); }
            RefreshQuickMenuUi();
        };
        _window.QuickMenuCard.ShelfRequested += (_, _) => OpenShelf();
        _window.QuickMenuCard.ClipboardRequested += (_, _) => OpenClipboardHistory();
        _window.QuickMenuCard.MonitorSelected += (_, device) =>
        {
            _window.SelectMonitor(device);
            _director.SetQuickMenu(false, collapse: true);
            _window.Nudge();
        };
        _window.QuickMenuCard.SettingsRequested += (_, _) =>
        {
            _director.SetQuickMenu(false, collapse: true);
            _window.Nudge();
            _window.OpenSettings();
        };
        _window.QuickMenuCard.ExitRequested += (_, _) => _window.ExitApp();

        _window.ShelfCard.CloseRequested += (_, _) => { _director.SetShelf(false); _window.Nudge(); };
        _window.ShelfCard.ClearRequested += (_, _) => { _shelf.Clear(); RefreshShelfUi(); };
        _window.ShelfCard.RemoveRequested += (_, path) => { _shelf.Remove(path); RefreshShelfUi(); };
        _window.ShelfCard.CopyOneRequested += (_, path) => CopyFilesToClipboard(new[] { path });
        _window.ShelfCard.CopyAllRequested += (_, _) => CopyFilesToClipboard(_shelf.Items.Select(x => x.FullPath).ToArray());
        _window.ShelfCard.StatusMessage += (_, msg) => ShowToast("文件暂存", msg);

        _window.ClipboardCard.CloseRequested += (_, _) => { _director.SetClipboardHistory(false); _window.Nudge(); };
        _window.ClipboardCard.ClearRequested += (_, _) => { _clipboardHistory.Clear(); RefreshClipboardUi(); };
        _window.ClipboardCard.RemoveRequested += (_, id) => { _clipboardHistory.Remove(id); RefreshClipboardUi(); };
        _window.ClipboardCard.CopyRequested += (_, entry) => CopyHistoryEntry(entry);
        _window.ClipboardCard.TranslateRequested += (_, entry) =>
        {
            _director.SetClipboardHistory(false);
            _window.TranslateTextDirectly(entry.Text);
        };

        _window.CameraNotice.CloseRequested += (_, _) => ToggleCamera();

        _window.ExpandedTimer.ToggleRequested += (_, _) =>
        {
            if (_timer.IsCompleted)
                _timer.Reset();
            _timer.Toggle();
            PinTimer(expand: true);
        };
        _window.ExpandedTimer.ResetRequested += (_, _) =>
        {
            _timer.Reset();
            _timerPinned = false;
            _director.SetAmbient(AmbientPolicy.Choose(_services.Media.Current.IsPlaying, _services.Media.Current.IsOpen, false));
            SaveTimer();
            _window.ExpandedTimer.Render(_timer);
            _window.Nudge();
        };
        _window.ExpandedTimer.MinusRequested += (_, _) => AdjustTimer(-1);
        _window.ExpandedTimer.PlusRequested += (_, _) => AdjustTimer(1);
        _window.ExpandedTimer.StopwatchRequested += (_, _) =>
        {
            _timer.SetMode(TimerMode.Stopwatch);
            PinTimer(expand: true);
        };
        _window.ExpandedTimer.CountdownRequested += (_, _) =>
        {
            _timer.SetMode(TimerMode.Countdown);
            PinTimer(expand: true);
        };
    }

    public void OnContentRendered()
    {
        if (!_announceFinish)
            return;
        _announceFinish = false;
        ShowToast("时间到", "你离开的时候，倒计时已经结束");
    }

    public void Tick(DateTime now, double dt, bool dragActive)
    {
        var cameraReason = CameraPolicy.Classify(
            _director.CameraSession,
            _director.Expanded,
            _director.Occluded,
            dragActive);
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

        UpdateLive(dt);
        if (!_director.Expanded)
            _services.Media.ReleaseSessionPin();
        MaybeSaveTimer(now);
    }

    public bool TryOpenActiveToast()
    {
        if (_director.Mode == IslandMode.Toast && _toastCard is { } card
            && card.Launch.Kind != NotificationLaunchKind.None)
        {
            _ = OpenNotificationAsync(card);
            return true;
        }
        return false;
    }

    public void ShowToast(string title, string body, TimeSpan? hold = null)
    {
        _toastCard = null;
        _window.ToastNotice.SetToast(title, body);
        _director.PushNotice(IslandMode.Toast, DateTime.UtcNow, hold);
        _window.Nudge();
    }

    public void ToggleNotificationCenter()
    {
        var settings = _services.Settings;
        if (settings.NotificationCenter)
        {
            settings.NotificationCenter = false;
            SettingsStore.Save(settings);
            _services.Notifications.Stop();
            ShowToast(NotificationCopy.Title, NotificationCopy.Closed);
            return;
        }

        if (!settings.NotificationCenterExplained)
        {
            settings.NotificationCenterExplained = true;
            SettingsStore.Save(settings);
            ShowToast(NotificationCopy.Title, NotificationCopy.FirstUse, NoticePolicy.GuidanceHold);
        }

        _ = EnableNotificationCenterAsync(prompt: true);
    }

    public async Task EnableNotificationCenterAsync(bool prompt)
    {
        var settings = _services.Settings;
        NotificationAccess access;
        try
        {
            access = prompt
                ? await _services.Notifications.RequestAccessAsync()
                : _services.Notifications.ReadAccess();
        }
        catch (Exception ex)
        {
            Log.Info(NotificationLog.Failed(ex.HResult));
            access = NotificationAccess.Unavailable;
        }

        Log.Info(NotificationLog.Access(access));
        if (!NotificationAccessPolicy.MayListen(true, access))
        {
            _services.Notifications.Stop();
            if (prompt)
            {
                settings.NotificationCenter = false;
                SettingsStore.Save(settings);
            }

            ExplainNotificationAccess(access, openSettings: prompt && access == NotificationAccess.Denied);
            return;
        }

        settings.NotificationCenter = true;
        SettingsStore.Save(settings);
        _services.Notifications.Start();
        if (prompt)
            ShowToast(NotificationCopy.Title, NotificationCopy.Allowed, NoticePolicy.GuidanceHold);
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

    public void ToggleCamera()
    {
        if (CameraIsOpen)
        {
            ReleaseCamera(collapseUi: true);
            _window.Nudge();
            return;
        }

        if (!CameraPolicy.MayStart(userRequested: true, occluded: _director.Occluded))
        {
            ShowToast("摄像头", "先退出全屏或关闭隐身，再打开摄像头");
            return;
        }

        _ = StartCameraAsync();
    }

    public void ReleaseCamera(bool collapseUi)
    {
        _deviceOpen = false;
        if (_services.Camera.IsOpen)
            _services.Camera.Release();
        _window.CameraNotice.SetLive(false);
        if (collapseUi && (_director.CameraOpen || _director.Mode == IslandMode.Camera))
            _director.SetCamera(false);
    }

    public void OpenShelf()
    {
        if (CameraIsOpen)
            ReleaseCamera(collapseUi: false);
        _window.StopLiveTranslate(collapseUi: false);
        RefreshShelfUi();
        _director.SetShelf(true);
        _window.Nudge();
    }

    public void OpenClipboardHistory()
    {
        if (CameraIsOpen)
            ReleaseCamera(collapseUi: false);
        _window.StopLiveTranslate(collapseUi: false);
        RefreshClipboardUi();
        _director.SetClipboardHistory(true);
        _window.Nudge();
    }

    public void OpenQuickMenu(bool fromTouch = false)
    {
        RefreshQuickMenuUi();
        if (fromTouch)
            _director.ToggleQuickMenu(DateTime.UtcNow, fromTouch: true);
        else
            _director.SetQuickMenu(true);
        _window.MarkQuickMenuOpened();
        _window.Nudge();
    }

    public void ToggleQuickMenu(bool fromTouch = false)
    {
        if (!_director.QuickMenuOpen)
        {
            RefreshQuickMenuUi();
            _window.MarkQuickMenuOpened();
        }
        _director.ToggleQuickMenu(DateTime.UtcNow, fromTouch);
        _window.Nudge();
    }

    public void RefreshQuickMenuUi()
    {
        var skin = AppearancePolicy.ParseSkin(_services.Settings.IslandSkin);
        bool startup = false;
        try { startup = StartupRegistration.IsEnabled(); } catch { }
        _window.QuickMenuCard.RefreshState(
            skin,
            _services.Settings.Stealth,
            startup,
            _shelf.Count,
            _clipboardHistory.Count,
            MonitorEnumerator.Enumerate(),
            _services.Settings.MonitorDeviceName);
    }

    public void HandleMediaSwipe(TouchSwipeAction action)
    {
        if (action == TouchSwipeAction.MediaNext)
            _ = _services.Media.NextAsync();
        else if (action == TouchSwipeAction.MediaPrevious)
            _ = _services.Media.PreviousAsync();
    }

    public void OnFileDragHover(bool hovering)
    {
        _director.SetFileDragHover(hovering, DateTime.UtcNow);
        RefreshShelfUi();
        _window.Nudge();
    }

    public void OnFilesDropped(string[] paths)
    {
        var items = new List<ShelfItem>();
        var now = DateTime.UtcNow;
        foreach (var raw in paths)
        {
            if (string.IsNullOrWhiteSpace(raw))
                continue;
            try
            {
                bool isDir = Directory.Exists(raw);
                if (!isDir && !File.Exists(raw))
                    continue;
                string name = Path.GetFileName(raw.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar));
                if (string.IsNullOrWhiteSpace(name))
                    name = raw;
                long size = isDir ? 0 : new FileInfo(raw).Length;
                items.Add(new ShelfItem(raw, name, size, isDir, now));
            }
            catch { }
        }

        if (items.Count > 0)
            _shelf.AddRange(items);
        _director.SetFileDragHover(false, now);
        _director.SetShelf(true);
        RefreshShelfUi();
        _window.Nudge();
    }

    public void RecordClipboardText(string text)
    {
        if (_clipboardHistory.Record(text, DateTime.UtcNow))
            RefreshClipboardUi();
    }

    void RefreshShelfUi()
    {
        _window.ShelfCard.Render(_shelf.Items, _director.FileDragHover);
        _window.ExpandedIdle.SetCounts(_shelf.Count, _clipboardHistory.Count);
    }

    void RefreshClipboardUi()
    {
        _window.ClipboardCard.Render(_clipboardHistory.Entries);
        _window.ExpandedIdle.SetCounts(_shelf.Count, _clipboardHistory.Count);
    }

    void CopyFilesToClipboard(string[] paths)
    {
        var valid = new StringCollection();
        foreach (var p in paths)
        {
            if (File.Exists(p) || Directory.Exists(p))
                valid.Add(p);
        }
        if (valid.Count == 0)
        {
            ShowToast("文件暂存", "没有可复制的有效文件");
            return;
        }
        try
        {
            System.Windows.Clipboard.SetFileDropList(valid);
            ShowToast("文件暂存", valid.Count == 1 ? "已复制 1 个文件，可直接粘贴" : $"已复制 {valid.Count} 个文件，可直接粘贴");
        }
        catch (Exception ex)
        {
            Log.Error("shelf-copy", ex);
            ShowToast("文件暂存", "写入剪贴板失败");
        }
    }

    void CopyHistoryEntry(ClipboardEntry entry)
    {
        _clipboardHistory.SuppressNext(entry.Text);
        _window.SuppressTranslationClipboardEcho();
        try
        {
            System.Windows.Clipboard.SetText(entry.Text);
            _director.SetClipboardHistory(false);
            ShowToast("剪贴板历史", "已回填到剪贴板");
        }
        catch (Exception ex)
        {
            Log.Error("history-copy", ex);
            ShowToast("剪贴板历史", "写入剪贴板失败");
        }
    }

    public void SaveTimer()
    {
        var state = _timer.Export();
        state.Pinned = _timerPinned;
        _services.Settings.Timer = state;
        SettingsStore.Save(_services.Settings);
        _lastTimerSaveUtc = DateTime.UtcNow;
    }

    void MaybeSaveTimer(DateTime now)
    {
        if (!_timer.IsRunning || now - _lastTimerSaveUtc < TimeSpan.FromSeconds(15))
            return;
        SaveTimer();
    }

    void PinTimer(bool expand)
    {
        _timerPinned = true;
        _director.SetAmbient(AmbientKind.Timer);
        if (expand)
            _director.Click(DateTime.UtcNow);
        SaveTimer();
        _window.ExpandedTimer.Render(_timer);
        _window.CompactTimer.SetText(TimerLabel());
        _window.Nudge();
    }

    void AdjustTimer(double minutes)
    {
        _timer.AddMinutes(minutes);
        _timerPinned = true;
        SaveTimer();
        _window.ExpandedTimer.Render(_timer);
    }

    void OnMedia()
    {
        var now = _services.Media.Current;
        _window.CompactMedia.SetArt(now.Art);
        _window.ExpandedMedia.Apply(now);
        _timeline.Update(
            now.Position,
            now.Start,
            now.End,
            now.IsPlaying,
            now.TimelineUpdatedUtc == default ? DateTime.UtcNow : now.TimelineUpdatedUtc);
        _director.SetAmbient(AmbientPolicy.Choose(now.IsPlaying, now.IsOpen, _timerPinned));
        _window.UpdateTooltip();
        _window.Nudge();
    }

    void UpdateLive(double dt)
    {
        if (_director.Mode == IslandMode.Media && _services.Media.Current.IsOpen)
        {
            var duration = _services.Media.Current.End - _services.Media.Current.Start;
            if (duration < TimeSpan.Zero)
                duration = TimeSpan.Zero;
            if (_director.Expanded)
                _window.ExpandedMedia.SetProgress(_timeline.Estimate(DateTime.UtcNow), duration, _timeline.HasDuration);
            _wavePhase += dt;
            _window.CompactMedia.SetWave(_wavePhase, _services.ServicesStarted ? _services.Volume.ReadPeak() ?? 0.62 : 0.62, _services.Media.Current.IsPlaying);
        }

        if (_director.Mode == IslandMode.Timer)
        {
            if (_director.Expanded)
                _window.ExpandedTimer.Render(_timer);
            else
                _window.CompactTimer.SetText(TimerLabel());
        }

        if (_director.Mode == IslandMode.Idle)
        {
            if (_director.Expanded)
                _window.ExpandedIdle.SetClock(DateTime.Now);
            else
                _window.CompactIdle.Update(DateTime.Now, _services.SystemMonitor.Current);
        }

        if (_director.Mode == IslandMode.Volume)
            _window.VolumeNotice.RefreshBar();
    }

    string TimerLabel()
    {
        if (_timer.IsCompleted)
            return "时间到";
        return _timer.Mode == TimerMode.Countdown
            ? TimeFormat.Countdown(_timer.Remaining)
            : TimeFormat.Stopwatch(_timer.Display);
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
        _window.ToastNotice.SetIncoming(card.AppName, card.Title, card.Summary);
        _director.PushNotice(IslandMode.Toast, DateTime.UtcNow);
        _window.Nudge();
    }

    async Task OpenNotificationAsync(NotificationCard card)
    {
        bool opened = false;
        try
        {
            opened = await _services.Notifications.OpenAsync(card);
        }
        catch (Exception ex)
        {
            Log.Info(NotificationLog.Failed(ex.HResult));
        }

        if (!opened)
            ShowToast(NotificationCopy.Title, NotificationCopy.OpenFailed);
    }

    async Task StartCameraAsync()
    {
        ReleaseCamera(collapseUi: false);
        _window.StopLiveTranslate(collapseUi: false);
        _director.SetCamera(true);
        _window.CameraNotice.ShowWaiting();
        _window.Nudge();
        var error = await _services.Camera.StartAsync();
        if (!_director.CameraOpen)
        {
            ReleaseCamera(collapseUi: false);
            return;
        }

        if (!string.IsNullOrEmpty(error) || !_services.Camera.IsOpen)
        {
            _deviceOpen = false;
            _window.CameraNotice.ShowError(string.IsNullOrEmpty(error) ? "打不开摄像头。" : error);
            _director.ShowCameraMessage(DateTime.UtcNow);
            _window.Nudge();
            return;
        }

        _deviceOpen = true;
        _window.CameraNotice.SetLive(true);
        _window.Nudge();
    }
}
