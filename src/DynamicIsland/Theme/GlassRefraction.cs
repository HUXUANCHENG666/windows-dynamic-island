using System.Diagnostics;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using DynamicIsland.Core.Geometry;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Motion;
using DynamicIsland.Services;

namespace DynamicIsland.Visuals;

/// <summary>捕获/渲染各一任务、完成槽一个；引用计数 pad 和池化像素不复制整张捕获、不冻结新 WPF 图。</summary>
sealed class GlassRefractionBuffer : IDisposable, IAsyncDisposable
{
    public const int Pad = LiquidRefraction.DefaultPad;
    readonly object _gate = new();
    /// <summary>磨砂强度：翻译卡片打开时放大采样半径，让背后的画面柔化。</summary>
    double _frostSpread = 1;
    readonly IGlassCaptureSource _capture;
    readonly GlassCaptureWorker _captureWorker;
    public GlassRefractionBuffer(IGlassCaptureSource? capture = null)
    {
        _capture = capture ?? new GlassCapture();
        _captureWorker = new GlassCaptureWorker(_capture.Dispose);
    }
    readonly GlassDiagnostics _stats = new();
    readonly LiquidSurface _field = new();
    readonly GlassD3D9Bridge _d3d9 = new();
    readonly record struct SharedGpuFrame(IntPtr Handle, int Width, int Height, GlassFrameGeometry Geometry, long Started, long ReadyAt, bool HasLiveInterior);
    GlassGpuRenderer? _gpu;
    CapturedPad? _pad;
    GlassPixels? _ready;
    SharedGpuFrame? _readyShared;
    WriteableBitmap? _bitmap;
    bool _renderBusy, _captureBusy, _disposed, _renderQueued, _useField, _moving;
    bool _gpuImage, _visible, _usingSharedD3D;
    GlassFrameGeometry _view;
    double _viewDpi = 1, _radius;
    LiquidOpticsFrame _optics;
    GlassFrameGeometry _shown;
    bool _shownLive;
    long _shownCapture, _minCapture;
    long _renderedPadId;
    GlassFrameGeometry _renderedView;
    double _renderedDpi, _renderedRadius, _renderedFrost;
    double _backdropLuma = 0.25;
    public Action? FrameReady;
    public Action<string>? Diagnostics;
    Task _renderTask = Task.CompletedTask, _captureTask = Task.CompletedTask;
    int _epoch;
    DateTime _retry;
    public ImageSource? Image => _visible && !_gpuImage ? _bitmap : null;
    public ImageSource? Shade => null;
    public ImageSource? GpuImage => _visible && _gpuImage ? (_usingSharedD3D ? _d3d9.Image : _bitmap) : null;
    public double BackdropLuma { get { lock (_gate) return _backdropLuma; } }
    public bool AllowLiveInterior;
    public PerformanceProfile PerformanceProfile { get; set; } = PerformanceProfile.Auto;
    public bool IsIntegratedGpu => _gpu?.IsIntegratedGpu ?? false;
    public bool EffectiveLowPower => GlassWork.IsLowPowerBudget(PerformanceProfile, IsIntegratedGpu);
    bool HasDisplayedImage => _usingSharedD3D ? _d3d9.Image != null : _bitmap != null;
    public bool HasVisibleGlass => _visible && HasDisplayedImage;
    public bool CaptureInFlight { get { lock (_gate) return _captureBusy; } }
    public void Clear()
    {
        lock (_gate) { _epoch++; _minCapture = Stopwatch.GetTimestamp(); _renderedPadId = 0; _ready?.Dispose(); _ready = null; _readyShared = null; _pad?.Dispose(); _pad = null; }
        _d3d9.Clear();
        _bitmap = null; _visible = false; _usingSharedD3D = false; _shownLive = false;
    }

    public bool TryPresent(int w, int h, double radius, LiquidSurface? surface, bool moving,
        double dpi = 1, int left = 0, int top = 0, double scaleX = 1, double scaleY = 1,
        LiquidOpticsFrame optics = default, double frostSpread = 1)
    {
        bool surfaceSettled = surface == null || surface.IsSettled;
        lock (_gate)
        {
            _view = new(w, h, left, top, scaleX, scaleY); _viewDpi = dpi;
            _radius = radius; _moving = moving; _optics = optics; _frostSpread = frostSpread;
            _useField = surface != null;
            surface?.CopySnapshotTo(_field);
        }
        bool updated = false;
        // 只在输出尺寸会对旧位图明显拉伸时撤下；快拖造成的位移/帧龄绝不能把玻璃关成全透明。
        if (_visible && HasDisplayedImage && !GlassFrameGeometry.ShouldKeepDisplayedBitmap(_shown, _view, dpi, _moving))
        { _visible = false; updated = true; }
        updated |= PresentReady();
        lock (_gate)
        {
            if (_disposed) return false;
            // 脏检查：静止、波纹与惯性已收敛、且捕获垫边/几何/DPI/圆角/磨砂均未变化时，跳过重复 GPU 着色，大幅降低核显占用。
            bool clean = _visible && HasDisplayedImage
                && !moving && !optics.IsActive && surfaceSettled
                && _pad != null && _pad.Id == _renderedPadId
                && _renderedView == _view
                && Math.Abs(_renderedDpi - dpi) < 0.001
                && Math.Abs(_renderedRadius - radius) < 0.1
                && Math.Abs(_renderedFrost - frostSpread) < 0.01;
            if (!clean)
            {
                if (_renderBusy) { _renderQueued = true; _stats.Busy(); }
                else if (w >= 8 && h >= 8) QueueRender_NoLock();
            }
        }
        if (_stats.Report() is { } report) { Log.Info(report); Diagnostics?.Invoke(report); }
        return updated;
    }

    // 容量为 1 的最新几何邮箱：忙时记住当前位，工人一空就立刻按最新位置重采样，不排队积压。
    void QueueRender_NoLock()
    {
        _renderBusy = true;
        _renderQueued = false;
        int epoch = _epoch;
        var capture = _captureTask;
        var view = _view;
        double dpi = _viewDpi, radius = _radius, scaleX = view.ScaleX, scaleY = view.ScaleY;
        bool moving = _moving, useField = _useField;
        var optics = _optics;
        int w = view.Width, h = view.Height, left = view.Left, top = view.Top;
        _renderTask = Task.Run(async () =>
        {
            long start = Stopwatch.GetTimestamp();
            GlassPixels? frame = null;
            CapturedPad? pad = null;
            bool invokeReady = false;
            try
            {
                lock (_gate) { if (!_disposed) pad = _pad?.Retain(); }
                // 已有可重采样的垫边时不要等捕获：位置按当前几何立即扭曲，捕获在旁路更新。
                if (pad == null || !UsablePad(pad, left, top, w, h, scaleX, scaleY))
                {
                    pad?.Dispose(); pad = null;
                    await capture.ConfigureAwait(false);
                    lock (_gate) { if (!_disposed) pad = _pad?.Retain(); }
                    if (pad != null && !GlassFrameGeometry.CanResample(Stopwatch.GetElapsedTime(pad.Started).TotalMilliseconds))
                    { pad.Dispose(); pad = null; }
                    // 不完全覆盖也保留：越界样本为 0，总比整段没有玻璃好。
                }
                var submitted = new GlassFrameGeometry(w, h, left, top, scaleX, scaleY);
                frame = Render(pad, w, h, radius, useField ? _field : null, moving, dpi, left, top, start, scaleX, scaleY, optics, _frostSpread, out var sharedFrame);
                // 零回读模式直接跳过 staging 轮询；仅在回读模式下轮询最新已完成帧。
                if (sharedFrame == null)
                {
                    for (int i = 0; _gpu != null && i < 3; i++)
                    {
                        long poll = Stopwatch.GetTimestamp();
                        var newer = _gpu.PollFrame(); _stats.Time(5, poll);
                        frame = PreferCloser(frame, newer, submitted);
                        if (frame != null && GlassFrameGeometry.PositionError(frame.Geometry, submitted) <= 0.5)
                            break;
                        if (i == 2 || !_gpu.WaitForReadbackProbe()) break;
                    }
                }
                lock (_gate)
                {
                    if (sharedFrame is { } sf && !_disposed && epoch == _epoch)
                    {
                        _stats.Completed(true);
                        _ready?.Dispose(); _ready = null;
                        _readyShared = sf with { ReadyAt = Stopwatch.GetTimestamp() };
                        _renderedPadId = pad?.Id ?? 0;
                        _renderedView = view;
                        _renderedDpi = dpi;
                        _renderedRadius = radius;
                        _renderedFrost = _frostSpread;
                        invokeReady = true;
                    }
                }
            }
            catch (Exception ex)
            {
                Debug.WriteLine($"Glass skipped: {ex.GetType().Name}");
                _gpu?.Dispose(); _gpu = null; _retry = DateTime.UtcNow.AddSeconds(10);
            }
            finally
            {
                pad?.Dispose(); _stats.Time(1, start);
                lock (_gate)
                {
                    bool published = false;
                    if (frame != null)
                    {
                        _stats.Completed(frame.Gpu);
                        if (_disposed || epoch != _epoch) frame.Dispose();
                        else if (_ready != null && !GlassFrameGeometry.ShouldPresent(frame.Geometry, _view, _viewDpi, _ready.Geometry, true, frame.HasLiveInterior, _ready.HasLiveInterior, _moving))
                        { frame.Dispose(); _stats.Dropped(1); }
                        else
                        {
                            frame.ReadyAt = Stopwatch.GetTimestamp();
                            if (_ready != null) { _ready.Dispose(); _stats.Replaced(); }
                            _ready = frame;
                            published = true;
                        }
                    }
                    if (published)
                    {
                        _renderedPadId = pad?.Id ?? 0;
                        _renderedView = view;
                        _renderedDpi = dpi;
                        _renderedRadius = radius;
                        _renderedFrost = _frostSpread;
                        invokeReady = true;
                    }
                    if (!_disposed && epoch == _epoch && _renderQueued && _view.Width >= 8 && _view.Height >= 8)
                        QueueRender_NoLock();
                    else
                    {
                        _renderBusy = false;
                        if (_disposed) { _gpu?.Dispose(); _gpu = null; }
                    }
                }
                if (invokeReady) FrameReady?.Invoke();
            }
        });
    }

    // UI thread; completion can commit before the next animation tick without launching more work.
    public bool PresentReady()
    {
        GlassPixels? ready;
        SharedGpuFrame? shared;
        lock (_gate) { ready = _ready; _ready = null; shared = _readyShared; _readyShared = null; }
        bool updated = false;
        if (shared is { } sf)
        {
            ready?.Dispose();
            if (sf.Started < _minCapture)
                return false;
            long start = Stopwatch.GetTimestamp();
            if (_d3d9.TryPresent(sf.Handle, sf.Width, sf.Height))
            {
                _shown = sf.Geometry; _shownLive = sf.HasLiveInterior; _shownCapture = sf.Started;
                _gpuImage = true; _usingSharedD3D = true; _visible = true; updated = true; _stats.Ui();
                _stats.Time(4, sf.Started);
                _stats.Time(6, sf.ReadyAt);
                _stats.Time(2, start);
                return true;
            }
            // D3D9 共享纹理在本机不可用时，_d3d9.IsSupported 自动置 false，下一帧无缝走回读路径。
            _usingSharedD3D = false;
            return false;
        }
        if (ready != null)
        {
            if (ready.Started < _minCapture
                || !GlassFrameGeometry.ShouldPresent(ready.Geometry, _view, _viewDpi, _shown, _visible && _bitmap != null, ready.HasLiveInterior, _shownLive, _moving))
            { ready.Dispose(); _stats.Dropped(1); return false; }
            long start = Stopwatch.GetTimestamp();
            try
            {
                if (_bitmap == null || _bitmap.PixelWidth != ready.Width || _bitmap.PixelHeight != ready.Height)
                    _bitmap = new WriteableBitmap(ready.Width, ready.Height, 96, 96, PixelFormats.Pbgra32, null);
                _bitmap.WritePixels(new Int32Rect(0, 0, ready.Width, ready.Height), ready.Pixels, ready.Width * 4, 0);
                _shown = ready.Geometry; _shownLive = ready.HasLiveInterior; _shownCapture = ready.Started;
                _gpuImage = ready.Gpu; _usingSharedD3D = false; _visible = true; updated = true; _stats.Ui();
                _stats.Time(4, ready.Started);
                _stats.Time(6, ready.ReadyAt);
            }
            finally { ready.Dispose(); _stats.Time(2, start); }
        }
        return updated;
    }



    static GlassPixels? PreferCloser(GlassPixels? current, GlassPixels? candidate, GlassFrameGeometry target)
    {
        if (candidate == null) return current;
        if (current == null) return candidate;
        if (GlassFrameGeometry.PositionError(candidate.Geometry, target)
            < GlassFrameGeometry.PositionError(current.Geometry, target) - 0.5)
        { current.Dispose(); return candidate; }
        candidate.Dispose();
        return current;
    }

    static double EstimateLuma(CapturedPad pad)
    {
        int pw = pad.Width + 2 * Pad;
        int ph = pad.Height + 2 * Pad;
        if (pw < 4 || ph < 4 || pad.Pixels.Length < pw * ph)
            return 0.25;
        double sum = 0;
        int count = 0;
        // 4x4 稀疏采样，耗时微秒级，计算当前背景平均亮度（0~1）
        for (int gy = 0; gy < 4; gy++)
        {
            int y = Pad + (int)((gy + 0.5) * pad.Height / 4.0);
            y = Math.Clamp(y, 0, ph - 1);
            int row = y * pw;
            for (int gx = 0; gx < 4; gx++)
            {
                int x = Pad + (int)((gx + 0.5) * pad.Width / 4.0);
                x = Math.Clamp(x, 0, pw - 1);
                int bgra = pad.Pixels[row + x];
                int a = (bgra >> 24) & 255;
                if (a < 16)
                    continue;
                int r = (bgra >> 16) & 255;
                int g = (bgra >> 8) & 255;
                int b = bgra & 255;
                sum += (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
                count++;
            }
        }
        return count > 0 ? sum / count : 0.25;
    }

    static bool UsablePad(CapturedPad pad, int left, int top, int w, int h, double scaleX, double scaleY) =>
        GlassFrameGeometry.CanResample(Stopwatch.GetElapsedTime(pad.Started).TotalMilliseconds);

    GlassPixels? Render(CapturedPad? pad, int w, int h, double radius, LiquidSurface? field, bool moving,
        double dpi, int left, int top, long start, double scaleX, double scaleY, LiquidOpticsFrame optics, double frostSpread, out SharedGpuFrame? sharedFrame)
    {
        sharedFrame = null;
        long captured = pad?.Started ?? start;
        var geometry = new GlassFrameGeometry(w, h, left, top, scaleX, scaleY);
        if (GlassWork.PreferGpu && _gpu == null && DateTime.UtcNow >= _retry)
        {
            _gpu = GlassGpuRenderer.TryCreate();
            if (_gpu == null) _retry = DateTime.UtcNow.AddSeconds(10);
            else Log.Info($"glass gpu init integrated={_gpu.IsIntegratedGpu} low-power={EffectiveLowPower} zero-readback={_d3d9.IsSupported}");
        }
        bool lowPower = EffectiveLowPower;
        if (_gpu != null)
        {
            _gpu.LowPowerMode = lowPower;
            _gpu.ZeroReadbackEnabled = _d3d9.IsSupported;
            long submit = Stopwatch.GetTimestamp();
            bool healthy = _gpu.TryPresent(pad?.Pixels, pad == null ? 0 : pad.Width + 2 * Pad,
                pad == null ? 0 : pad.Height + 2 * Pad, w, h, pad?.Width ?? w, pad?.Height ?? h,
                radius, field, moving, dpi, pad?.Radius ?? radius, left - (pad?.Left ?? left), top - (pad?.Top ?? top), captured, pad?.Id ?? 0, scaleX, scaleY, optics, pad?.HasLiveInterior ?? false, geometry, frostSpread);
            _stats.Time(3, submit);
            if (healthy)
            {
                if (_gpu.UsedZeroReadback && _gpu.SharedHandle != IntPtr.Zero)
                {
                    sharedFrame = new SharedGpuFrame(_gpu.SharedHandle, _gpu.SharedWidth, _gpu.SharedHeight, geometry, captured, 0, pad?.HasLiveInterior ?? false);
                    return null;
                }
                _stats.Dropped(_gpu.Dropped);
                if (_gpu.Skipped) _stats.GpuBusy();
                return _gpu.TakeFrame();
            }
            _gpu.Dispose(); _gpu = null; _retry = DateTime.UtcNow.AddSeconds(10);
        }
        double scale = Math.Min(1, Math.Min(GlassWork.OutputLongSide(moving), pad?.HasLiveInterior == true ? GlassWork.CpuLiveOutputCap(lowPower) : GlassWork.IdleOutputLongSide) / (double)Math.Max(w, h));
        int ow = Math.Max(8, (int)Math.Round(w * scale)), oh = Math.Max(8, (int)Math.Round(h * scale));
        var result = new GlassPixels(ow, oh, false, captured) { Geometry = geometry };
        bool live = pad?.HasLiveInterior ?? false;
        GlassCpuRenderer.Render(result.Pixels, ow, oh, w, h, radius, dpi, field,
            pad?.Pixels, pad?.Width ?? w, pad?.Height ?? h, pad?.Radius ?? radius,
            left - (pad?.Left ?? left), top - (pad?.Top ?? top), scaleX, scaleY, optics, live, frostSpread);
        result.HasLiveInterior = live && GlassUnderlay.OutputHasOpaqueCenter(result.Pixels, ow, oh);
        return result;
    }

    public bool TryBeginCapture(int left, int top, int w, int h, int visualLeft, int visualTop,
        int visualW, int visualH, double radius, double dpi)
    {
        lock (_gate)
        {
        if (_disposed || _captureBusy) return false;
        _captureBusy = true;
        int epoch = _epoch;
        _captureTask = _captureWorker.Run(() =>
        {
            long start = Stopwatch.GetTimestamp(); CapturedPad? frame = null;
            bool underlay; lock (_gate) underlay = AllowLiveInterior;
            try { frame = _capture.Capture(left, top, w, h, radius, dpi, visualLeft, visualTop, visualW, visualH, underlay); }
            catch (Exception ex) { Debug.WriteLine($"Glass capture skipped: {ex.GetType().Name}"); }
            bool ok;
            lock (_gate)
            {
                ok = frame != null && !_disposed && epoch == _epoch;
                if (ok)
                {
                    _pad?.Dispose();
                    _pad = frame;
                    _backdropLuma = EstimateLuma(frame!);
                    // 新捕获就绪时若渲染工人空闲且已有有效视口，立即触发一次着色，避免等待下一次 80ms 慢周期。
                    if (!_renderBusy && _view.Width >= 8 && _view.Height >= 8)
                        QueueRender_NoLock();
                }
                else frame?.Dispose();
                _captureBusy = false;
            }
            _stats.Time(0, start); _stats.Capture(ok, frame?.Duplication ?? false);
        });
        return true;
        }
    }
    public async ValueTask DisposeAsync()
    {
        while (true)
        {
            Task draining;
            lock (_gate)
            {
                Dispose();
                draining = Task.WhenAll(_captureTask, _renderTask, _captureWorker.Completion);
                if (!_renderBusy && !_captureBusy)
                {
                    _gpu?.Dispose(); _gpu = null;
                    break;
                }
            }
            try { await draining.ConfigureAwait(false); }
            catch { /* 工人收尾异常不能挡住释放。 */ }
        }
    }
    public void Dispose()
    {
        lock (_gate)
        {
            _disposed = true; _ready?.Dispose(); _ready = null; _readyShared = null;
            _pad?.Dispose(); _pad = null;
            _captureWorker.Dispose();
            if (!_renderBusy) { _gpu?.Dispose(); _gpu = null; }
        }
        _d3d9.Dispose();
    }
}
