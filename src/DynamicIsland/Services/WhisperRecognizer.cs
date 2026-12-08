using DynamicIsland.Core.LiveTranslate;
using Whisper.net;
using Whisper.net.LibraryLoader;

namespace DynamicIsland.Services;

/// <summary>
/// 封装 Whisper 模型的下载校验、损坏重试、Vulkan 优先加载与流式/终稿双解码器推理。
/// 推理与释放通过信号量串行化，且不向原生 ProcessAsync 传中止令牌，避免原生 C++/Vulkan 仍在读内存时被提前 Dispose 触发 0xc0000005 闪退。
/// </summary>
internal sealed class WhisperRecognizer : IDisposable, IAsyncDisposable
{
    readonly SemaphoreSlim _inferenceLock = new(1, 1);
    WhisperFactory? _factory;
    WhisperProcessor? _stream;
    WhisperProcessor? _final;
    volatile bool _disposed;

    public readonly record struct RecognitionResult(string Text, string? Language);

    public async Task<string?> EnsureLoadedAsync(
        string sourceLanguage,
        Action<LiveTranslateSnapshot> publish,
        CancellationToken token,
        bool lowPower = false)
    {
        bool retried = false;
        while (_factory == null)
        {
            token.ThrowIfCancellationRequested();
            if (!WhisperModelStore.IsReady())
            {
                publish(new(LiveTranslatePhase.Downloading, LiveTranslateCopy.Connecting, 0, true));
                await WhisperModelStore.DownloadAsync(
                    (message, progress) => publish(new(LiveTranslatePhase.Downloading, message, progress, true)),
                    token).ConfigureAwait(false);
            }

            publish(new(LiveTranslatePhase.Loading, LiveTranslateCopy.LoadingModel, null, false));
            PreferVulkanThenCpu();
            await _inferenceLock.WaitAsync(token).ConfigureAwait(false);
            try
            {
                if (_disposed)
                    throw new OperationCanceledException(token);
                _factory = WhisperFactory.FromPath(WhisperModelStore.FilePath);
                _final = CreateProcessor(_factory, accurate: true, sourceLanguage, lowPower);
                _stream = CreateProcessor(_factory, accurate: false, sourceLanguage, lowPower);
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested)
            {
                ReleaseNativeLocked();
                throw;
            }
            catch (Exception ex)
            {
                ReleaseNativeLocked();
                if (LiveTranslateCopy.TryNativeLibraryError(ex, out var message))
                    return message;
                if (retried)
                    throw;
                retried = true;
                WhisperModelStore.TryDeleteCorrupt();
            }
            finally
            {
                _inferenceLock.Release();
            }
        }

        return null;
    }

    public async Task<RecognitionResult> RecognizeAsync(float[] samples, bool final, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        await _inferenceLock.WaitAsync(token).ConfigureAwait(false);
        try
        {
            if (_disposed)
                throw new OperationCanceledException(token);
            var processor = final ? _final : _stream;
            if (processor == null)
                throw new InvalidOperationException("Whisper recognizer is not initialized.");

            var parts = new List<string>();
            string? language = null;
            // 关键：传入 CancellationToken.None 让单次原生 whisper_full 完整返回，防止 Whisper.net 后台线程在 Dispose 后继续读写已释放内存。
            await foreach (var part in processor.ProcessAsync(samples, CancellationToken.None).ConfigureAwait(false))
            {
                if (token.IsCancellationRequested)
                    continue;
                language ??= part.Language;
                if (!string.IsNullOrWhiteSpace(part.Text))
                    parts.Add(part.Text.Trim());
            }

            token.ThrowIfCancellationRequested();
            return new RecognitionResult(LiveTranslatePolicy.Collapse(string.Join(" ", parts)), language);
        }
        finally
        {
            _inferenceLock.Release();
        }
    }

    static void PreferVulkanThenCpu()
    {
        RuntimeOptions.RuntimeLibraryOrder =
        [
            RuntimeLibrary.Vulkan,
            RuntimeLibrary.Cpu
        ];
    }

    static WhisperProcessor CreateProcessor(WhisperFactory factory, bool accurate, string language, bool lowPower)
    {
        int threads = Math.Clamp(Environment.ProcessorCount / 2, 2, lowPower ? 4 : 6);
        var builder = factory.CreateBuilder()
            .WithLanguage(language)
            .WithThreads(threads)
            .WithMaxLastTextTokens(256)
            .WithTemperature(0);
        if (accurate)
            builder = builder.WithBeamSearchSamplingStrategy(beam => beam.WithBeamSize(lowPower ? 2 : 3));
        return builder.Build();
    }

    void ReleaseNativeLocked()
    {
        try { _stream?.Dispose(); }
        finally
        {
            _stream = null;
            try { _final?.Dispose(); }
            finally
            {
                _final = null;
                _factory?.Dispose();
                _factory = null;
            }
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (_disposed)
            return;
        _disposed = true;
        await _inferenceLock.WaitAsync().ConfigureAwait(false);
        try { ReleaseNativeLocked(); }
        finally { _inferenceLock.Release(); }
        _inferenceLock.Dispose();
    }

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        _inferenceLock.Wait();
        try { ReleaseNativeLocked(); }
        finally { _inferenceLock.Release(); }
        _inferenceLock.Dispose();
    }
}
