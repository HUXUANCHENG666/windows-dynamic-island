using System.Windows;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.LiveTranslate;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;
using DynamicIsland.Native;
using DynamicIsland.Services;

namespace DynamicIsland.Shell.Coordinators;

/// <summary>
/// 统一协调剪贴板翻译、实时音频翻译字幕流、翻译卡片命中检测与外部前台焦点归还。
/// </summary>
internal sealed class IslandTranslationCoordinator
{
    readonly IslandWindow _window;
    readonly AppSettings _settings;
    readonly IslandDirector _director;
    readonly Translator _translator;
    readonly LiveTranslateService _liveTranslate;

    readonly TranslateSession _translate = new();
    readonly LiveTranslateCaptionChain _liveCaptions = new();
    readonly LiveTranslationPump _livePump;
    readonly HashSet<Task> _clipboardTasks = new();

    CancellationTokenSource? _translateCts;
    DateTime _lastTranslateFault;
    IntPtr _foreignForeground;

    public bool IsLiveTranslateOpen =>
        _liveTranslate.IsRunning || _director.LiveTranslateOpen || _director.Mode == IslandMode.LiveTranslate;

    public bool HasStoredTranslation => _director.HasTranslation;

    public IslandTranslationCoordinator(
        IslandWindow window,
        AppSettings settings,
        IslandDirector director,
        Translator translator,
        LiveTranslateService liveTranslate)
    {
        _window = window;
        _settings = settings;
        _director = director;
        _translator = translator;
        _liveTranslate = liveTranslate;

        _livePump = new LiveTranslationPump((request, api, token) => _translator.TranslateAsync(request, api, token), action =>
        {
            if (_window.IsShuttingDown || _window.Dispatcher.HasShutdownStarted || _window.Dispatcher.HasShutdownFinished)
                return;
            try
            {
                _window.Dispatcher.BeginInvoke(() =>
                {
                    if (!_window.IsShuttingDown && !_window.Dispatcher.HasShutdownStarted)
                        action();
                });
            }
            catch (InvalidOperationException) when (_window.Dispatcher.HasShutdownStarted || _window.Dispatcher.HasShutdownFinished) { }
        });

        _livePump.Completed += (work, result) =>
        {
            if (!_director.LiveTranslateOpen || !_liveCaptions.Complete(work.CaptionId, result, work.Recognized))
                return;
            _window.LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
            _window.LiveTranslateNotice.ShowStatus(_liveCaptions.HasPending ? LiveTranslateCopy.Translating : LiveTranslateCopy.Listening, true, null, false);
            _window.Nudge();
        };

        _livePump.Failed += work =>
        {
            if (!_director.LiveTranslateOpen || !_liveCaptions.FailRevision(work.CaptionId, work.Recognized))
                return;
            _window.LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
            _window.LiveTranslateNotice.ShowStatus("翻译暂不可用；原文与已有译文已保留。", true, null, false);
        };

        _livePump.Diagnostic += message =>
        {
            Log.Info($"live-translate request {message}");
            if (message.StartsWith("translate: ", StringComparison.Ordinal))
                ShowTranslateFault(message["translate: ".Length..]);
        };

        _liveTranslate.Status += OnLiveTranslateStatus;
        _liveTranslate.Transcript += OnLiveTranslateTranscript;
    }

    public void WireViews()
    {
        _window.TranslateNotice.SetDirection(TranslatePolicy.Parse(_settings.TranslateDirection));
        _window.TranslateNotice.ConfirmClicked += (_, _) => ConfirmTranslation();
        _window.TranslateNotice.CopyRequested += (_, text) => CopyTranslation(text);
        _window.TranslateNotice.DismissClicked += (_, _) => DismissTranslation();
        _window.TranslateNotice.ResultMenuClosed += (_, _) => OnTranslationMenuClosed();
        _window.TranslateNotice.DirectionClicked += (_, direction) =>
        {
            _settings.TranslateDirection = TranslatePolicy.ToSetting(direction);
            SettingsStore.Save(_settings);
            _window.TranslateNotice.SetDirection(direction);
            if (_translate.SendAuthorized)
                ConfirmTranslation();
        };
        _window.LiveTranslateNotice.CloseRequested += (_, _) => ToggleLiveTranslate();
        _window.LiveTranslateNotice.CancelRequested += (_, _) => _liveTranslate.CancelDownload();
    }

    public void SetLiveLanguages(string source, string target)
    {
        _settings.LiveSourceLanguage = string.IsNullOrWhiteSpace(source) ? "auto" : source.Trim();
        _settings.LiveTargetLanguage = string.IsNullOrWhiteSpace(target) ? "zh-CN" : target.Trim();
        SettingsStore.Save(_settings);
    }

    public void SetTranslateDirection(TranslateDirection direction)
    {
        _settings.TranslateDirection = TranslatePolicy.ToSetting(direction);
        SettingsStore.Save(_settings);
        _window.TranslateNotice.SetDirection(direction);
    }

    public void SetTranslateProviders(TranslateApiOptions active, IReadOnlyList<TranslateApiOptions> profiles)
    {
        foreach (var profile in profiles)
            TranslateProviderSettings.Save(_settings, profile);
        TranslateProviderSettings.Save(_settings, active);
        SettingsStore.Save(_settings);
        _livePump.ChangeProvider(active);
    }

    public void SetTranslateApi(TranslateApiKind kind, string? url, string? model, string? key)
    {
        _settings.TranslateApi = TranslateApiPolicy.ToSetting(kind);
        _settings.TranslateApiUrl = string.IsNullOrWhiteSpace(url) ? null : url.Trim();
        _settings.TranslateApiModel = string.IsNullOrWhiteSpace(model) ? null : model.Trim();
        _settings.TranslateApiKey = string.IsNullOrWhiteSpace(key) ? null : key.Trim();
        SettingsStore.Save(_settings);
    }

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
            _window.ShowToast("翻译", "现在读不到剪贴板");
            return;
        }

        var trimmed = text.Trim();
        if (trimmed.Length == 0 || trimmed.Length > TranslatePolicy.MaxInviteChars || !TranslatePolicy.ContainsLanguage(trimmed))
        {
            _window.ShowToast("翻译", "剪贴板里没有可翻译的文字");
            return;
        }

        _translate.SetPending(trimmed);
        _window.TranslateNotice.ShowInvite(trimmed);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        _window.Nudge();
        ConfirmTranslation();
    }

    public void SuppressClipboardEcho() => _translate.SuppressClipboardEcho();

    public void TranslateTextDirectly(string text)
    {
        var trimmed = text.Trim();
        if (trimmed.Length == 0 || trimmed.Length > TranslatePolicy.MaxInviteChars || !TranslatePolicy.ContainsLanguage(trimmed))
        {
            _window.ShowToast("翻译", "这段文字无法翻译");
            return;
        }
        _translate.SetPending(trimmed);
        _window.TranslateNotice.ShowInvite(trimmed);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        _window.Nudge();
        ConfirmTranslation();
    }

    public void OnClipboardInvite()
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

        _window.RecordClipboardHistory(text);
        if (!_translate.OfferClipboard(text))
            return;
        _window.TranslateNotice.ShowInvite(_translate.PendingText ?? text);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        _window.Nudge();
    }

    public void PaintTranslationRecall()
    {
        if (!_director.IsShowingTranslation || _director.LastTranslation is not string text)
            return;
        if (_window.TranslateNotice.IsShowing(text))
            return;
        _window.TranslateNotice.ShowResult(text);
    }

    public void ShowStoredTranslation()
    {
        if (!_director.RevealTranslation(DateTime.UtcNow) || _director.LastTranslation is not string text)
        {
            _window.ShowToast("翻译", "还没有译文");
            return;
        }

        _window.TranslateNotice.ShowResult(text);
        _window.Nudge();
    }

    public void ToggleLiveTranslate()
    {
        if (_window.IsShuttingDown)
            return;
        if (IsLiveTranslateOpen)
        {
            StopLiveTranslate(collapseUi: true);
            _window.RefreshSettingsIfOpen();
            _window.Nudge();
            return;
        }

        if (_window.CameraIsOpen)
            _window.ReleaseCamera(collapseUi: false);
        _ = StartLiveTranslateAsync();
    }

    public void StopLiveTranslate(bool collapseUi)
    {
        _ = _livePump.StopAsync();
        _liveTranslate.Stop();
        if (_window.IsShuttingDown)
            return;
        _liveCaptions.Reset();
        _window.LiveTranslateNotice.ClearSubtitle();
        if (collapseUi && (_director.LiveTranslateOpen || _director.Mode == IslandMode.LiveTranslate))
            _director.SetLiveTranslate(false);
        _window.RefreshSettingsIfOpen();
        _window.Nudge();
    }

    public void CancelPending()
    {
        _translateCts?.Cancel();
        _ = _livePump.StopAsync();
    }

    public Task DrainAsync() =>
        Task.WhenAll(_livePump.StopAsync(close: true), Task.WhenAll(_clipboardTasks.ToArray()));

    public bool HitCaptionScroll()
    {
        if (!_director.LiveTranslateOpen || !_window.LiveTranslateNotice.IsVisible)
            return false;
        if (!NativeMethods.GetCursorPos(out var point))
            return false;
        if (HitElement(_window.LiveTranslateNotice.CloseTranslate, point))
            return false;
        if (_window.LiveTranslateNotice.CancelDownload.IsVisible && HitElement(_window.LiveTranslateNotice.CancelDownload, point))
            return false;
        if (_window.LiveTranslateNotice.ResizeHandle.IsVisible && HitElement(_window.LiveTranslateNotice.ResizeHandle, point))
            return true;
        return HitElement(_window.LiveTranslateNotice.CaptionScroll, point);
    }

    public TranslationHit HitTranslation()
    {
        if (!_window.TranslateNotice.ResultIsSelectable || !_director.IsShowingTranslation)
            return TranslationHit.None;
        if (!NativeMethods.GetCursorPos(out var point))
            return TranslationHit.None;
        if (HitElement(_window.TranslateNotice.ResultBox, point))
            return TranslationHit.ResultText;
        if (_window.TranslateNotice.CopyButton.IsVisible && HitElement(_window.TranslateNotice.CopyButton, point))
            return TranslationHit.CopyControl;
        if (_window.TranslateNotice.CloseButton.IsVisible && HitElement(_window.TranslateNotice.CloseButton, point))
            return TranslationHit.DismissControl;
        return TranslationHit.None;
    }

    public void RememberForeignForeground(IntPtr self)
    {
        var current = NativeMethods.GetForegroundWindow();
        if (current != IntPtr.Zero && current != self)
            _foreignForeground = current;
    }

    public void RestoreForeignForegroundIfIdle()
    {
        if (_director.PointerInside || _director.SelectionHold || _window.TranslateNotice.IsResultMenuOpen)
            return;
        RestoreForeignForeground();
    }

    public void RestoreForeignForeground()
    {
        _window.Focusable = false;
        _window.TranslateNotice.BlurResult();
        var target = _foreignForeground;
        _foreignForeground = IntPtr.Zero;
        if (target == IntPtr.Zero)
            return;
        NativeMethods.SetForegroundWindow(target);
    }

    void ShowTranslateFault(string message)
    {
        var now = DateTime.UtcNow;
        if (now - _lastTranslateFault < TimeSpan.FromSeconds(10))
            return;
        _lastTranslateFault = now;
        string shortText = message.Length > 30 ? message[..30] + "…" : message;
        _window.ShowToast("翻译没成", shortText);
    }

    void ConfirmTranslation()
    {
        var request = _translate.Confirm(TranslatePolicy.Parse(_settings.TranslateDirection));
        if (request is null)
        {
            _window.TranslateNotice.ShowError("没有可翻译的文字");
            _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
            _window.Nudge();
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
        _window.TranslateNotice.ShowBusy(request.Clipped);
        _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
        _window.Nudge();
        try
        {
            Log.Info($"translate send {request.Text.Length} {request.Source}->{request.Target}");
            var result = await _translator.TranslateAsync(request, TranslateProviderSettings.Read(_settings), token);
            if (token.IsCancellationRequested || _window.IsShuttingDown)
                return;
            _translate.RememberResult(result);
            _director.ShowTranslationResult(result, DateTime.UtcNow);
            _window.TranslateNotice.ShowResult(result);
            _window.Nudge();
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception ex)
        {
            Log.Info("translate failed " + ex.GetType().Name);
            if (!token.IsCancellationRequested && !_window.IsShuttingDown)
            {
                _window.TranslateNotice.ShowError(ex is InvalidOperationException ? ex.Message : "翻译没有完成。");
                _director.PushNotice(IslandMode.Translate, DateTime.UtcNow);
                _window.Nudge();
            }
        }
        finally
        {
            if (ReferenceEquals(_translateCts, cts))
                _translateCts = null;
        }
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
        _window.Nudge();
    }

    void DismissTranslation()
    {
        _translate.ForgetResult();
        _director.DismissTranslation(DateTime.UtcNow);
        RestoreForeignForeground();
        _window.Nudge();
    }

    void OnTranslationMenuClosed()
    {
        if (_director.SelectionHold)
            return;
        if (!_window.CursorOutsidePill())
            return;
        _director.PointerExited(DateTime.UtcNow);
        RestoreForeignForeground();
        _window.EnsureLoopsSynced();
    }

    Task StartLiveTranslateAsync()
    {
        StopLiveTranslate(collapseUi: false);
        _director.SetLiveTranslate(true);
        _liveCaptions.Reset();
        _window.LiveTranslateNotice.ClearSubtitle();
        _window.LiveTranslateNotice.ShowStatus(LiveTranslateCopy.LoadingModel, working: true, progress: null, canCancel: false);
        Log.Info("live-translate start");
        _livePump.Start();
        _liveTranslate.Start(_settings.LiveSourceLanguage, _window.EffectiveLowPower);
        _window.Nudge();
        return Task.CompletedTask;
    }

    void OnLiveTranslateStatus(LiveTranslateSnapshot snapshot)
    {
        if (_window.IsShuttingDown)
            return;
        if (snapshot.Phase == LiveTranslatePhase.Off && !_director.LiveTranslateOpen)
            return;
        if (snapshot.Phase == LiveTranslatePhase.Listening)
            _liveCaptions.MarkListening(DateTime.UtcNow);
        bool working = snapshot.Phase is LiveTranslatePhase.Downloading or LiveTranslatePhase.Loading
            or LiveTranslatePhase.Listening or LiveTranslatePhase.Recognizing;
        var message = snapshot.Message;
        if (snapshot.Phase == LiveTranslatePhase.Listening && _liveCaptions.HasPending)
            message = LiveTranslateCopy.Translating;
        _window.LiveTranslateNotice.ShowStatus(message, working, snapshot.Progress, snapshot.CanCancel);
        if (!_director.LiveTranslateOpen && snapshot.Phase is not LiveTranslatePhase.Off)
            _director.SetLiveTranslate(true);
        _window.Nudge();
    }

    void OnLiveTranslateTranscript(int utteranceId, string text, string? language, bool final)
    {
        if (_window.IsShuttingDown || !_director.LiveTranslateOpen)
            return;
        var edit = _liveCaptions.AcceptUtterance(utteranceId, text, DateTime.UtcNow, final,
            alreadyChinese: TranslatePolicy.LooksChinese(text));
        if (edit.Id == 0)
            return;
        _window.LiveTranslateNotice.ShowCaptions(_liveCaptions.Items);
        if (!LiveTranslatePolicy.IsUsableTranscript(text))
        {
            Log.Info($"live-translate skip unusable chars={text.Length}");
            _window.Nudge();
            return;
        }
        string recognized = edit.Recognized;
        var plan = LiveTranslatePolicy.Plan(recognized, language,
            _settings.LiveSourceLanguage, _settings.LiveTargetLanguage);
        if (plan.Decision == LiveTranslateDecision.AlreadyChinese)
        {
            Log.Info($"live-translate skip chinese chars={recognized.Length}");
            _livePump.Remove(edit.Id);
            _window.LiveTranslateNotice.ShowStatus(LiveTranslateCopy.AlreadyChinese, true, null, false);
            _window.Nudge();
            return;
        }
        if (plan.Request is not { } request)
        {
            Log.Info("live-translate skip no-request");
            return;
        }
        if (!_liveCaptions.NeedsTranslation(edit.Id))
        {
            Log.Info("live-translate skip already-translated");
            _window.Nudge();
            return;
        }
        var api = TranslateProviderSettings.Read(_settings);
        if (!TranslateApiPolicy.IsReady(api))
        {
            Log.Info($"live-translate skip api-not-ready kind={api.Kind}");
            _liveCaptions.Fail(edit.Id);
            _window.LiveTranslateNotice.ShowStatus(LiveTranslateCopy.ApiNotConfigured, true, null, false);
        }
        else
        {
            Log.Info($"live-translate enqueue chars={recognized.Length} kind={api.Kind}");
            _livePump.Enqueue(new(edit.Id, recognized, request with { Text = recognized, Clipped = false }, api));
            _window.LiveTranslateNotice.ShowStatus(LiveTranslateCopy.Translating, true, null, false);
        }
        _window.Nudge();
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
}
