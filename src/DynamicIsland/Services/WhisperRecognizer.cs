using DynamicIsland.Core.LiveTranslate;
using Whisper.net;
using Whisper.net.LibraryLoader;

namespace DynamicIsland.Services;

/// <summary>
/// 封装 Whisper 模型的下载校验、损坏重试、Vulkan 优先加载与流式/终稿双解码器推理。
/// </summary>
internal sealed class WhisperRecognizer : IDisposable
{
    WhisperFactory? _factory;
    WhisperProcessor? _stream;
    WhisperProcessor? _final;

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
            try
            {
                _factory = WhisperFactory.FromPath(WhisperModelStore.FilePath);
                _final = CreateProcessor(_factory, accurate: true, sourceLanguage, lowPower);
                _stream = CreateProcessor(_factory, accurate: false, sourceLanguage, lowPower);
            }
            catch (Exception ex)
            {
                Dispose();
                if (LiveTranslateCopy.TryNativeLibraryError(ex, out var message))
                    return message;
                if (retried)
                    throw;
                retried = true;
                WhisperModelStore.TryDeleteCorrupt();
            }
        }

        return null;
    }

    public async Task<RecognitionResult> RecognizeAsync(float[] samples, bool final, CancellationToken token)
    {
        var processor = final ? _final : _stream;
        if (processor == null)
            throw new InvalidOperationException("Whisper recognizer is not initialized.");

        var parts = new List<string>();
        string? language = null;
        await foreach (var part in processor.ProcessAsync(samples, token).ConfigureAwait(false))
        {
            language ??= part.Language;
            if (!string.IsNullOrWhiteSpace(part.Text))
                parts.Add(part.Text.Trim());
        }

        return new RecognitionResult(LiveTranslatePolicy.Collapse(string.Join(" ", parts)), language);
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

    public void Dispose()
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
}
