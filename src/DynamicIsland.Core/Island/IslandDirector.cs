using DynamicIsland.Core.Translation;

namespace DynamicIsland.Core.Island;

/// <summary>
/// 岛上“现在该显示什么”的状态机。时间由调用方传入，方便测试。
/// 悬停或点击展开；鼠标离开后稍等再收回。
/// 音量、电量、通知会暂时撑开岛。如果你正看着展开的内容，新提示先排队，离开后再出现。
/// 译文一旦出来就钉住：鼠标离开不会马上收起。收起也不丢掉文字，直到用户关掉，或复制之后再离开。
/// </summary>
public sealed class IslandDirector
{
    public AmbientKind Ambient { get; private set; } = AmbientKind.Idle;
    public bool Expanded { get; private set; }
    public IslandMode Mode { get; private set; } = IslandMode.Idle;
    public bool PointerInside { get; private set; }
    public bool Occluded { get; private set; }
    public bool CameraOpen { get; private set; }
    public bool LiveTranslateOpen { get; private set; }
    public bool ShelfOpen { get; private set; }
    public bool ClipboardHistoryOpen { get; private set; }
    public bool QuickMenuOpen { get; private set; }
    public bool TouchSession { get; private set; }
    public bool PreferIdleHome { get; private set; }
    public bool FileDragHover { get; private set; }
    public string? LastTranslation { get; private set; }
    public bool TranslationCopied { get; private set; }

    /// <summary>当前展开卡片能否在播放/计时与原主界面之间双击互切。</summary>
    public bool CanToggleHomeView =>
        Expanded
        && _notice is null
        && Ambient != AmbientKind.Idle
        && Mode is IslandMode.Idle or IslandMode.Media or IslandMode.Timer;

    /// <summary>全屏或隐身时收成小点。提示弹出来的那一会儿不是小点。</summary>
    public bool ShowAsDot => Occluded && !Expanded;

    /// <summary>
    /// 用户打开的预览还在。鼠标离开、拖动吸附都不能把它收起来。
    /// 音量或通知短暂盖住预览时，设备也继续开着，提示结束再回到摄像头。
    /// </summary>
    public bool CameraSession => CameraOpen && (Mode == IslandMode.Camera || _notice is not null);

    /// <summary>
    /// 用户打开的实时翻译还在。鼠标离开、音量或通知短暂盖住，都不会把它关掉。
    /// 开着的时候岛保持展开，方便字幕叠在全屏视频上面。
    /// </summary>
    public bool LiveTranslateSession => LiveTranslateOpen && (Mode == IslandMode.LiveTranslate || _notice is not null);
    public bool ShelfSession => ShelfOpen && (Mode == IslandMode.Shelf || _notice is not null);
    public bool ClipboardHistorySession => ClipboardHistoryOpen && (Mode == IslandMode.ClipboardHistory || _notice is not null);
    public bool QuickMenuSession => QuickMenuOpen && (Mode == IslandMode.QuickMenu || _notice is not null);

    /// <summary>还有一条没被关掉的译文。</summary>
    public bool HasTranslation => !string.IsNullOrWhiteSpace(LastTranslation);

    /// <summary>译文正铺在岛上，不是邀请或别的提示。</summary>
    public bool IsShowingTranslation =>
        _translationOpen && Expanded && Mode == IslandMode.Translate && _notice is null;

    public bool SelectionHold => _selectionHold;

    IslandMode? _notice;
    DateTime _noticeUntil;
    IslandMode? _queued;
    DateTime _queuedAt;
    TimeSpan? _queuedHold;
    DateTime? _expandAt;
    DateTime? _collapseAt;
    bool _translationOpen;
    bool _selectionHold;
    bool _dropTranslationOnCollapse;
    bool _reopenTranslation;
    bool _resumeTranslation;

    public bool HasScheduledWork =>
        _expandAt != null || _collapseAt != null || _notice != null || _queued != null;

    public IslandFrame TargetFrame =>
        ShowAsDot ? IslandMetrics.StealthDot : IslandMetrics.FrameFor(Mode, Expanded);

    public static IslandMode Map(AmbientKind kind) => kind switch
    {
        AmbientKind.Media => IslandMode.Media,
        AmbientKind.Timer => IslandMode.Timer,
        _ => IslandMode.Idle
    };

    IslandMode EffectiveAmbientMode() => PreferIdleHome ? IslandMode.Idle : Map(Ambient);

    public void SetAmbient(AmbientKind ambient)
    {
        bool changed = Ambient != ambient;
        Ambient = ambient;
        if (changed)
            PreferIdleHome = false;
        if (_notice is null && Mode != IslandMode.Camera && !LiveTranslateOpen && !ShelfOpen && !ClipboardHistoryOpen && !QuickMenuOpen && !_translationOpen)
            Mode = EffectiveAmbientMode();
    }

    /// <summary>在播放/计时界面与原主界面（时钟+监控+快捷工具）之间手动互切，并保持到再次切回或状态变化。</summary>
    public bool ToggleHomeView()
    {
        if (!CanToggleHomeView)
            return false;

        if (Mode is IslandMode.Media or IslandMode.Timer)
        {
            PreferIdleHome = true;
            Mode = IslandMode.Idle;
        }
        else if (Mode == IslandMode.Idle && PreferIdleHome)
        {
            PreferIdleHome = false;
            Mode = Map(Ambient);
        }
        else
        {
            return false;
        }

        Expanded = true;
        _expandAt = null;
        _collapseAt = null;
        return true;
    }

    /// <summary>主动清除“停留原主界面”偏好（例如用户主动启动计时器或播放状态/曲目发生实质变化）。</summary>
    public void ClearHomePreference()
    {
        if (!PreferIdleHome)
            return;
        PreferIdleHome = false;
        if (_notice is null && Mode == IslandMode.Idle && !CameraOpen && !LiveTranslateOpen && !ShelfOpen && !ClipboardHistoryOpen && !QuickMenuOpen && !_translationOpen)
            Mode = Map(Ambient);
    }

    /// <summary>播放状态（播放/暂停）或切歌变化时自动结束“停留原主界面”，恢复呈现播放界面。</summary>
    public void NotifyPlaybackChanged()
    {
        if (Ambient == AmbientKind.Media)
            ClearHomePreference();
    }

    public void SetOccluded(bool occluded, DateTime now)
    {
        if (Occluded == occluded)
            return;
        Occluded = occluded;
        if (!occluded || _notice is not null || Mode == IslandMode.Camera || LiveTranslateSession || FileDragHover || QuickMenuOpen)
            return;
        if (ShelfOpen) ShelfOpen = false;
        if (ClipboardHistoryOpen) ClipboardHistoryOpen = false;
        if (_translationOpen && Mode == IslandMode.Translate)
        {
            ParkTranslation();
            Mode = EffectiveAmbientMode();
        }
        else if (Mode is IslandMode.Shelf or IslandMode.ClipboardHistory or IslandMode.QuickMenu)
        {
            Mode = EffectiveAmbientMode();
        }

        TouchSession = false;
        Expanded = false;
        _expandAt = null;
        _collapseAt = null;
    }

    public void SetCamera(bool open)
    {
        if (open)
        {
            ParkTranslation();
            LiveTranslateOpen = false;
            ShelfOpen = false;
            ClipboardHistoryOpen = false;
            QuickMenuOpen = false;
            CameraOpen = true;
            _notice = null;
            Mode = IslandMode.Camera;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        CameraOpen = false;
        if (Mode != IslandMode.Camera)
            return;
        Mode = EffectiveAmbientMode();
        _expandAt = null;
        if (Occluded || !PointerInside)
        {
            Expanded = false;
            _collapseAt = null;
        }
    }

    public void SetLiveTranslate(bool open)
    {
        if (open)
        {
            ParkTranslation();
            CameraOpen = false;
            ShelfOpen = false;
            ClipboardHistoryOpen = false;
            QuickMenuOpen = false;
            LiveTranslateOpen = true;
            _notice = null;
            Mode = IslandMode.LiveTranslate;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        LiveTranslateOpen = false;
        if (Mode != IslandMode.LiveTranslate)
            return;
        Mode = EffectiveAmbientMode();
        _expandAt = null;
        if (Occluded || !PointerInside)
        {
            Expanded = false;
            _collapseAt = null;
        }
    }

    public void SetShelf(bool open)
    {
        if (open)
        {
            ParkTranslation();
            CameraOpen = false;
            LiveTranslateOpen = false;
            ClipboardHistoryOpen = false;
            QuickMenuOpen = false;
            ShelfOpen = true;
            _notice = null;
            Mode = IslandMode.Shelf;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        ShelfOpen = false;
        FileDragHover = false;
        if (Mode != IslandMode.Shelf)
            return;
        Mode = EffectiveAmbientMode();
        _expandAt = null;
        if (Occluded || !PointerInside || TouchSession)
        {
            TouchSession = false;
            Expanded = false;
            _collapseAt = null;
        }
    }

    public void SetClipboardHistory(bool open)
    {
        if (open)
        {
            ParkTranslation();
            CameraOpen = false;
            LiveTranslateOpen = false;
            ShelfOpen = false;
            QuickMenuOpen = false;
            ClipboardHistoryOpen = true;
            _notice = null;
            Mode = IslandMode.ClipboardHistory;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        ClipboardHistoryOpen = false;
        if (Mode != IslandMode.ClipboardHistory)
            return;
        Mode = EffectiveAmbientMode();
        _expandAt = null;
        if (Occluded || !PointerInside || TouchSession)
        {
            TouchSession = false;
            Expanded = false;
            _collapseAt = null;
        }
    }

    /// <summary>从灵动岛直接展开或收起主题同步的快捷菜单（替代任务栏小菜单）。</summary>
    public void SetQuickMenu(bool open, bool collapse = false)
    {
        if (open)
        {
            ParkTranslation();
            ShelfOpen = false;
            ClipboardHistoryOpen = false;
            QuickMenuOpen = true;
            _notice = null;
            Mode = IslandMode.QuickMenu;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        QuickMenuOpen = false;
        if (Mode != IslandMode.QuickMenu)
            return;
        _expandAt = null;
        if (LiveTranslateOpen)
        {
            Mode = IslandMode.LiveTranslate;
            Expanded = true;
            _collapseAt = null;
            return;
        }
        if (CameraOpen && !Occluded)
        {
            Mode = IslandMode.Camera;
            Expanded = true;
            _collapseAt = null;
            return;
        }

        Mode = EffectiveAmbientMode();
        if (collapse || Occluded || !PointerInside || TouchSession)
        {
            TouchSession = false;
            Expanded = false;
            _collapseAt = null;
        }
    }

    public void ToggleQuickMenu(DateTime now, bool fromTouch = false)
    {
        if (QuickMenuOpen && Mode == IslandMode.QuickMenu)
        {
            SetQuickMenu(false, collapse: true);
            return;
        }

        if (fromTouch)
            TouchSession = true;
        SetQuickMenu(true);
    }

    /// <summary>触屏轻点胶囊背景：未展开时立即展开，已展开时再点空白处收起（避免触屏虚拟光标滞留导致卡在展开态）。</summary>
    public void Tap(DateTime now)
    {
        if (Occluded && !Expanded)
        {
            TouchSession = true;
            SetQuickMenu(true);
            return;
        }

        _collapseAt = null;
        _expandAt = null;
        _dropTranslationOnCollapse = false;

        if (!Expanded)
        {
            TouchSession = true;
            if (HasTranslation)
            {
                OpenStoredTranslation();
                return;
            }
            _reopenTranslation = false;
            Expanded = true;
            return;
        }

        if (Mode == IslandMode.QuickMenu)
        {
            SetQuickMenu(false, collapse: true);
            return;
        }
        if (Mode is IslandMode.Idle or IslandMode.Media or IslandMode.Timer)
        {
            CollapseNow(now);
        }
    }

    /// <summary>立即收起当前展开卡片（用于触屏边缘轻扫收起、外部点击或点按关闭）。</summary>
    public void CollapseNow(DateTime now)
    {
        TouchSession = false;
        PointerInside = false;
        _expandAt = null;
        _collapseAt = null;
        _selectionHold = false;
        _dropTranslationOnCollapse = false;
        _reopenTranslation = false;

        if (QuickMenuOpen)
        {
            SetQuickMenu(false, collapse: true);
            return;
        }
        if (ShelfOpen)
        {
            ShelfOpen = false;
            FileDragHover = false;
        }
        if (ClipboardHistoryOpen)
            ClipboardHistoryOpen = false;
        if (IsShowingTranslation)
        {
            CollapseKeepingTranslation(now);
            return;
        }
        if (CameraSession || LiveTranslateSession)
            return;

        _notice = null;
        Mode = EffectiveAmbientMode();
        Expanded = false;
    }

    public void SetFileDragHover(bool hovering, DateTime now)
    {
        FileDragHover = hovering;
        if (hovering)
        {
            SetShelf(true);
            return;
        }
        if (ShelfOpen && !PointerInside)
            _collapseAt = now + LeaveDelay();
    }

    public void ShowCameraMessage(DateTime now)
    {
        ParkTranslation();
        LiveTranslateOpen = false;
        CameraOpen = false;
        _notice = null;
        Mode = IslandMode.Camera;
        Expanded = true;
        _expandAt = null;
        _collapseAt = now + TimeSpan.FromSeconds(6);
    }

    public void ShowTranslationResult(string? text, DateTime now)
    {
        if (string.IsNullOrWhiteSpace(text))
            return;
        LastTranslation = text.Trim();
        TranslationCopied = false;
        if (LiveTranslateOpen)
            return;
        OpenStoredTranslation();
    }

    public void SetTranslationSelection(bool active)
    {
        _selectionHold = active;
        if (active)
            _collapseAt = null;
    }

    public void MarkTranslationCopied()
    {
        if (HasTranslation)
            TranslationCopied = true;
    }

    /// <summary>收起岛，但留下译文，悬停、点击或托盘还能再打开。</summary>
    public void CollapseKeepingTranslation(DateTime now)
    {
        _selectionHold = false;
        _dropTranslationOnCollapse = false;
        _reopenTranslation = false;
        if (_notice is null && Mode == IslandMode.Translate)
            Mode = EffectiveAmbientMode();
        _translationOpen = false;
        if (_notice is null)
            Expanded = false;
        _expandAt = null;
        _collapseAt = null;
    }

    /// <summary>用户明确关掉。译文不再保留。</summary>
    public void DismissTranslation(DateTime now)
    {
        LastTranslation = null;
        TranslationCopied = false;
        _translationOpen = false;
        _selectionHold = false;
        _dropTranslationOnCollapse = false;
        _reopenTranslation = false;
        if (_notice is null && Mode == IslandMode.Translate)
        {
            Mode = EffectiveAmbientMode();
            Expanded = false;
            _expandAt = null;
            _collapseAt = null;
        }
    }

    public bool RevealTranslation(DateTime now)
    {
        if (!HasTranslation || Occluded || LiveTranslateOpen)
            return false;
        OpenStoredTranslation();
        return true;
    }

    public void PointerEntered(DateTime now)
    {
        TouchSession = false;
        PointerInside = true;
        _dropTranslationOnCollapse = false;
        if (Occluded && !Expanded)
            return;
        _collapseAt = null;
        if (Occluded)
            return;
        if (!Expanded && HasTranslation)
        {
            _reopenTranslation = true;
            _expandAt ??= now + NoticePolicy.HoverExpandDelay;
            return;
        }

        _reopenTranslation = false;
        if (!Expanded)
            _expandAt ??= now + NoticePolicy.HoverExpandDelay;
    }

    public void PointerExited(DateTime now)
    {
        PointerInside = false;
        _expandAt = null;
        _reopenTranslation = false;
        bool resultOpen = IsShowingTranslation;
        if (TranslationGesture.ShouldHoldAgainstPointerLeave(resultOpen, TranslationCopied, _selectionHold))
        {
            _collapseAt = null;
            _dropTranslationOnCollapse = false;
            return;
        }

        if (resultOpen && TranslationCopied)
        {
            _dropTranslationOnCollapse = true;
            _collapseAt = now + LeaveDelay();
            return;
        }

        if (QuickMenuOpen)
        {
            _collapseAt = null;
            return;
        }

        if (!Expanded || CameraSession || LiveTranslateSession || ShelfSession || FileDragHover)
        {
            _collapseAt = null;
            return;
        }

        _collapseAt = now + LeaveDelay();
    }

    public void Click(DateTime now)
    {
        if (Occluded && !Expanded)
            return;
        PointerInside = true;
        _collapseAt = null;
        _expandAt = null;
        _dropTranslationOnCollapse = false;
        if (!Expanded && HasTranslation)
        {
            OpenStoredTranslation();
            return;
        }

        _reopenTranslation = false;
        Expanded = true;
    }

    /// <summary>
    /// Tray click. The pointer is down by the clock, not on the island, so this must not
    /// pretend the cursor is inside. A second click while it is open and unhovered closes it.
    /// Otherwise it stays open for a few seconds, or until the pointer actually arrives and leaves.
    /// </summary>
    public void TrayClick(DateTime now)
    {
        if (CameraSession || LiveTranslateSession)
            return;

        if (Expanded && !PointerInside)
        {
            if (IsShowingTranslation)
            {
                CollapseKeepingTranslation(now);
                return;
            }

            _collapseAt = now;
            return;
        }

        if (!Expanded && HasTranslation)
        {
            OpenStoredTranslation();
            return;
        }

        Expanded = true;
        _expandAt = null;
        if (!PointerInside)
            _collapseAt = now + TimeSpan.FromSeconds(5);
    }

    public void PushNotice(IslandMode mode, DateTime now, TimeSpan? hold = null)
    {
        if (mode is not (IslandMode.Volume or IslandMode.Battery or IslandMode.Toast or IslandMode.Translate))
            throw new ArgumentOutOfRangeException(nameof(mode));

        if (_notice == mode)
        {
            _noticeUntil = now + (hold ?? NoticePolicy.Hold(mode));
            return;
        }

        // 摄像头不算“正在读内容”。提示马上盖上去，结束再回到预览，设备不因此关掉。
        bool interacting = !Occluded && PointerInside && Expanded && _notice is null
            && Mode is IslandMode.Media or IslandMode.Timer or IslandMode.Idle;
        if (interacting)
        {
            _queued = mode;
            _queuedAt = now;
            _queuedHold = hold;
            return;
        }

        Present(mode, now, hold);
    }

    public void Tick(DateTime now)
    {
        if (_expandAt is DateTime expandAt && now >= expandAt)
        {
            _expandAt = null;
            if (PointerInside)
            {
                if (_reopenTranslation && HasTranslation)
                    OpenStoredTranslation();
                else
                    Expanded = true;
            }

            _reopenTranslation = false;
        }

        if (_notice is not null && now >= _noticeUntil)
            EndNotice(now);

        if (CameraSession || LiveTranslateSession || ShelfSession || QuickMenuSession || FileDragHover || TranslationGesture.ShouldHoldAgainstPointerLeave(
                IsShowingTranslation, TranslationCopied, _selectionHold))
            _collapseAt = null;

        if (_collapseAt is DateTime collapseAt && now >= collapseAt && !PointerInside && !_selectionHold)
        {
            _collapseAt = null;
            if (_dropTranslationOnCollapse && Mode == IslandMode.Translate && _notice is null)
            {
                LastTranslation = null;
                TranslationCopied = false;
                _translationOpen = false;
            }
            else if (_translationOpen && Mode == IslandMode.Translate && _notice is null)
            {
                _translationOpen = false;
            }

            _dropTranslationOnCollapse = false;
            if (_notice != null)
            {
                EndNotice(now);
                return;
            }
            else if (Mode is IslandMode.Translate or IslandMode.ClipboardHistory or IslandMode.QuickMenu)
            {
                ClipboardHistoryOpen = false;
                QuickMenuOpen = false;
                Mode = EffectiveAmbientMode();
            }

            TouchSession = false;
            Expanded = false;
            PromoteQueue(now);
        }
    }

    void OpenStoredTranslation()
    {
        CameraOpen = false;
        _resumeTranslation = false;
        _translationOpen = true;
        _notice = null;
        _dropTranslationOnCollapse = false;
        _reopenTranslation = false;
        Mode = IslandMode.Translate;
        Expanded = true;
        _expandAt = null;
        _collapseAt = null;
    }

    void ParkTranslation()
    {
        _translationOpen = false;
        _dropTranslationOnCollapse = false;
        _reopenTranslation = false;
    }

    TimeSpan LeaveDelay() => Occluded
        ? TimeSpan.FromMilliseconds(240)
        : NoticePolicy.HoverCollapseDelay;

    void EndNotice(DateTime now)
    {
        _notice = null;
        if (CameraOpen && !Occluded)
        {
            _resumeTranslation = false;
            Mode = IslandMode.Camera;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        if (LiveTranslateOpen)
        {
            _resumeTranslation = false;
            Mode = IslandMode.LiveTranslate;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        if (QuickMenuOpen)
        {
            _resumeTranslation = false;
            Mode = IslandMode.QuickMenu;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        if (ShelfOpen)
        {
            _resumeTranslation = false;
            Mode = IslandMode.Shelf;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }

        if (ClipboardHistoryOpen && !Occluded && PointerInside)
        {
            _resumeTranslation = false;
            Mode = IslandMode.ClipboardHistory;
            Expanded = true;
            _expandAt = null;
            _collapseAt = null;
            return;
        }
        ClipboardHistoryOpen = false;

        if (_resumeTranslation && HasTranslation && !Occluded && PointerInside)
        {
            OpenStoredTranslation();
            return;
        }

        _resumeTranslation = false;
        Mode = EffectiveAmbientMode();
        if (Occluded || !PointerInside)
        {
            Expanded = false;
            _collapseAt = null;
            PromoteQueue(now);
        }
        else
        {
            Expanded = true;
        }
    }

    void Present(IslandMode mode, DateTime now, TimeSpan? hold = null)
    {
        _resumeTranslation = IsShowingTranslation && mode != IslandMode.Translate;
        ParkTranslation();
        _notice = mode;
        _noticeUntil = now + (hold ?? NoticePolicy.Hold(mode));
        Mode = mode;
        Expanded = true;
        _expandAt = null;
        _collapseAt = null;
    }

    void PromoteQueue(DateTime now)
    {
        if (_queued is not IslandMode queued)
            return;

        var age = now - _queuedAt;
        var hold = _queuedHold;
        _queued = null;
        _queuedHold = null;
        if (age > NoticePolicy.QueueLife(queued))
            return;

        Present(queued, now, hold);
    }
}
