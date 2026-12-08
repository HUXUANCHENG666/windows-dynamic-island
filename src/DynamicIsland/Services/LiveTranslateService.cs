using System.Windows.Threading;
using DynamicIsland.Core.LiveTranslate;

namespace DynamicIsland.Services;

enum LiveTranslatePhase
{
    Off,
    Downloading,
    Loading,
    Listening,
    Recognizing,
    Error
}

readonly record struct LiveTranslateSnapshot(
    LiveTranslatePhase Phase,
    string Message,
    double? Progress,
    bool CanCancel);

/// <summary>
/// 编排系统内录（<see cref="LoopbackCapture"/>）、语音分段队列与本地识别（<see cref="WhisperRecognizer"/>）。
/// 字幕文本通过 Transcript 交给协调器去翻译；不把原始音频或识别结果写进磁盘或日志。
/// </summary>
sealed class LiveTranslateService : IDisposable, IAsyncDisposable
{
    readonly Dispatcher _dispatcher;
    readonly AsyncSessionOwner _owner = new();
    volatile bool _running;
    volatile string _sourceLanguage = "auto";
    volatile bool _lowPower;

    public LiveTranslateService(Dispatcher dispatcher)
    {
        _dispatcher = dispatcher;
        _owner.Faulted += ex => Log.Info($"live-translate session fault type={ex.GetType().Name} hr=0x{ex.HResult:X8}");
    }

    public bool IsRunning => _running;
    public event Action<LiveTranslateSnapshot>? Status;
    public event Action<int, string, string?, bool>? Transcript;

    public void Start(string sourceLanguage = "auto", bool lowPower = false)
    {
        if (_running)
            return;
        _sourceLanguage = string.IsNullOrWhiteSpace(sourceLanguage) ? "auto" : sourceLanguage;
        _lowPower = lowPower;
        _running = true;
        _owner.Start(RunSessionAsync);
    }

    public void CancelDownload()
    {
        _dispatcher.VerifyAccess();
        Stop();
        Status?.Invoke(new(LiveTranslatePhase.Error, LiveTranslateCopy.Cancelled, null, false));
    }

    public void Stop() { _running = false; _ = _owner.StopAsync(); }
    public Task StopAsync() { _running = false; return _owner.StopAsync(); }

    async Task RunSessionAsync(int epoch, CancellationToken token)
    {
        await using var recognizer = new WhisperRecognizer();
        await using var capture = new LoopbackCapture();
        using var stopCapture = token.Register(capture.RequestStop);
        var segmenter = new SpeechSegmenter();
        var queue = new RecognitionWorkQueue();
        var gate = new object();
        using var wake = new SemaphoreSlim(0, 1);
        long lastAudioLog = 0;

        void Audio(float[] samples)
        {
            if (token.IsCancellationRequested)
                return;
            LogAudioLevelIfDue(samples, ref lastAudioLog);
            lock (gate)
            {
                if (token.IsCancellationRequested)
                    return;
                int dropped = queue.Dropped;
                foreach (var chunk in segmenter.Push(samples))
                    queue.Enqueue(chunk);
                if (queue.Dropped != dropped)
                {
                    Log.Info($"live-translate recognition overload dropped={queue.Dropped}");
                    Publish(epoch, new(LiveTranslatePhase.Recognizing, "识别繁忙，已跳过积压音频；已有字幕保留。", null, false));
                }
                if (queue.Count > 0 && wake.CurrentCount == 0)
                    wake.Release();
            }
        }

        void Failed(string message) => Post(epoch, () => Status?.Invoke(new(LiveTranslatePhase.Error, message, null, false)));
        capture.Audio += Audio;
        capture.Failed += Failed;

        string failureMessage = LiveTranslateCopy.DownloadFailed;
        try
        {
            failureMessage = LiveTranslateCopy.ModelLoadFailed;
            var nativeError = await recognizer.EnsureLoadedAsync(
                _sourceLanguage,
                snapshot => Publish(epoch, snapshot),
                token,
                lowPower: _lowPower).ConfigureAwait(false);
            if (nativeError != null)
            {
                Publish(epoch, new(LiveTranslatePhase.Error, nativeError, null, false));
                return;
            }

            token.ThrowIfCancellationRequested();
            failureMessage = LiveTranslateCopy.CaptureOpenFailed;
            await capture.StartAsync(token).ConfigureAwait(false);

            failureMessage = "识别中断；历史字幕已保留，请关闭后重试。";
            Publish(epoch, new(LiveTranslatePhase.Listening, LiveTranslateCopy.Listening, null, false));

            while (true)
            {
                await wake.WaitAsync(token).ConfigureAwait(false);
                while (true)
                {
                    SpeechChunk? next;
                    lock (gate) next = queue.Dequeue();
                    if (next is not { } chunk)
                        break;
                    token.ThrowIfCancellationRequested();
                    Publish(epoch, new(LiveTranslatePhase.Recognizing, chunk.Final ? LiveTranslateCopy.Recognizing : LiveTranslateCopy.Recording, null, false));
                    var result = await recognizer.RecognizeAsync(chunk.Samples, chunk.Final, token).ConfigureAwait(false);
                    // 空终稿也携带身份收束；不能把它过滤后让下一句覆盖上一句。
                    if (chunk.Final || LiveTranslatePolicy.IsUsableTranscript(result.Text))
                        Post(epoch, () => Transcript?.Invoke(chunk.UtteranceId, result.Text, result.Language, chunk.Final));
                    Publish(epoch, new(LiveTranslatePhase.Listening, LiveTranslateCopy.Listening, null, false));
                }
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
        catch (Exception ex)
        {
            Log.Info($"live-translate worker fault type={ex.GetType().Name} hr=0x{ex.HResult:X8}");
            Publish(epoch, new(LiveTranslatePhase.Error, failureMessage, null, false));
        }
        finally
        {
            capture.Audio -= Audio;
            capture.Failed -= Failed;
            await capture.DisposeAsync().ConfigureAwait(false);
            Log.Info($"live-translate session drained queued-dropped={queue.Dropped}");
            if (_owner.IsCurrent(epoch))
                _running = false;
        }
    }

    static void LogAudioLevelIfDue(float[] samples, ref long lastAudioLog)
    {
        long now = Environment.TickCount64;
        if (now - lastAudioLog < 3000)
            return;
        lastAudioLog = now;
        double sum = 0;
        for (int i = 0; i < samples.Length; i++)
            sum += samples[i] * samples[i];
        double rms = samples.Length > 0 ? Math.Sqrt(sum / samples.Length) : 0;
        Log.Info($"live-translate audio rms={rms:F4} blocks={samples.Length}");
    }

    void Post(int epoch, Action action)
    {
        if (!_owner.IsCurrent(epoch) || _dispatcher.HasShutdownStarted || _dispatcher.HasShutdownFinished)
            return;
        try
        {
            _dispatcher.BeginInvoke(() =>
            {
                if (_owner.IsCurrent(epoch) && !_dispatcher.HasShutdownStarted)
                    action();
            });
        }
        catch (InvalidOperationException) when (_dispatcher.HasShutdownStarted || _dispatcher.HasShutdownFinished) { }
    }

    void Publish(int epoch, LiveTranslateSnapshot snapshot) => Post(epoch, () => Status?.Invoke(snapshot));

    public void Dispose() { _running = false; _ = _owner.StopAsync(close: true); }
    public async ValueTask DisposeAsync() { _running = false; await _owner.StopAsync(close: true).ConfigureAwait(false); }
}
