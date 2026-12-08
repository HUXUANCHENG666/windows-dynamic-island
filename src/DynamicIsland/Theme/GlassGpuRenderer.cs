using System.Runtime.InteropServices;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Motion;
using SharpGen.Runtime;
using Vortice.Direct3D;
using Vortice.Direct3D11;
using Vortice.DXGI;
using Vortice.Mathematics;
using MapFlags = Vortice.Direct3D11.MapFlags;

namespace DynamicIsland.Visuals;

/// <summary>
/// 用 D3D11 在显卡上做局部多点边缘折射和高光（RGB 共用位置，不做色散）。
/// 初始化失败或设备丢失时由调用方退回 CPU；设备创建、着色器源码与三槽回读已分别拆分为独立组件。
/// </summary>
sealed class GlassGpuRenderer : IDisposable
{
    readonly GlassReadbackRing _readback = new();
    ID3D11Device? _device;
    ID3D11DeviceContext? _context;
    ID3D11VertexShader? _vs;
    ID3D11PixelShader? _ps;
    ID3D11SamplerState? _sampler;
    ID3D11Buffer? _constants;
    ID3D11Texture2D? _padTex;
    ID3D11ShaderResourceView? _padView;
    ID3D11Texture2D? _fieldTex;
    ID3D11ShaderResourceView? _fieldView;
    ID3D11Texture2D? _target;
    ID3D11RenderTargetView? _rtv;
    ID3D11Texture2D? _sharedTarget;
    IntPtr _sharedHandle;
    int _sharedW, _sharedH;
    bool _isWarp;
    long _lastPadVersion;
    float[] _heights = Array.Empty<float>();
    int[] _padUpload = Array.Empty<int>();
    int _padW, _padH, _fieldW, _fieldH, _outW, _outH;
    bool _lost;
    bool _disposed;

    public bool Skipped { get; private set; }
    public int Dropped => _readback.Dropped;
    public bool IsIntegratedGpu { get; private set; }
    public bool LowPowerMode { get; set; }
    public bool ZeroReadbackEnabled { get; set; }
    public IntPtr SharedHandle => _sharedHandle;
    public int SharedWidth => _sharedW;
    public int SharedHeight => _sharedH;
    public bool UsedZeroReadback { get; private set; }
    public bool IsAvailable => !_disposed && !_lost && _device != null && _context != null && _ps != null;
    public GlassPixels? TakeFrame() => _readback.TakeFrame();
    public bool WaitForReadbackProbe() => _readback.WaitForReadbackProbe();

    public static GlassGpuRenderer? TryCreate()
    {
        var gpu = new GlassGpuRenderer();
        try { if (gpu.Initialize()) return gpu; }
        catch { /* 不让编译器/设备初始化打掉窗口。 */ }
        gpu.Dispose();
        return null;
    }

#if GLASS_VERIFICATION
    // 仅 headless 验证项目编译此入口；正式程序绝不把 WARP 当硬件路径。
    public static GlassGpuRenderer? TryCreateWarpForVerification()
    {
        var gpu = new GlassGpuRenderer();
        try { if (gpu.Initialize(warp: true)) return gpu; }
        catch (Exception ex) { Console.Error.WriteLine(ex); }
        gpu.Dispose();
        return null;
    }
#endif

    bool Initialize(bool warp = false)
    {
        if (!GlassD3D11Host.TryCreateDevice(out _device, out _context, out bool isIntegrated, warp) || _device == null || _context == null)
            return false;
        _isWarp = warp;
        IsIntegratedGpu = isIntegrated;

        bool shader5 = (int)_device.FeatureLevel >= (int)FeatureLevel.Level_11_0;
        if (!GlassD3D11Host.TryCompileShader("VSMain", shader5 ? "vs_5_0" : "vs_4_0", out var vsBlob)
            && !GlassD3D11Host.TryCompileShader("VSMain", "vs_4_0", out vsBlob))
            return false;
        if (!GlassD3D11Host.TryCompileShader("PSMain", shader5 ? "ps_5_0" : "ps_4_0", out var psBlob)
            && !GlassD3D11Host.TryCompileShader("PSMain", "ps_4_0", out psBlob))
        {
            vsBlob?.Dispose();
            return false;
        }

        if (vsBlob == null || psBlob == null)
            return false;
        _vs = _device.CreateVertexShader(vsBlob, null);
        _ps = _device.CreatePixelShader(psBlob, null);
        vsBlob.Dispose();
        psBlob.Dispose();

        _sampler = _device.CreateSamplerState(new SamplerDescription
        {
            Filter = Filter.MinMagMipLinear,
            AddressU = TextureAddressMode.Clamp,
            AddressV = TextureAddressMode.Clamp,
            AddressW = TextureAddressMode.Clamp,
            MaxLOD = float.MaxValue,
            MinLOD = 0,
            MaxAnisotropy = 1,
            ComparisonFunc = ComparisonFunction.Never
        });

        _constants = _device.CreateBuffer(
            (uint)((Marshal.SizeOf<GlassGpuConstants>() + 15) / 16 * 16),
            BindFlags.ConstantBuffer,
            ResourceUsage.Dynamic,
            CpuAccessFlags.Write,
            ResourceOptionFlags.None,
            0);

        return _vs != null && _ps != null && _sampler != null && _constants != null;
    }

    public bool TryPresent(
        int[]? pad,
        int padW,
        int padH,
        int islandW,
        int islandH,
        int sourceIslandW,
        int sourceIslandH,
        double radius,
        LiquidSurface? surface,
        bool moving, double dpi = 1, double sourceRadius = 0, double shiftX = 0, double shiftY = 0,
        long started = 0, long captureVersion = 0, double scaleX = 1, double scaleY = 1,
        LiquidOpticsFrame optics = default, bool liveInterior = false, GlassFrameGeometry geometry = default,
        double frostSpread = 1)
    {
        if (!IsAvailable || islandW < 8 || islandH < 8)
            return false;

        try
        {
            Skipped = false;
            UsedZeroReadback = false;
            _readback.ResetFrameCounters();
            bool zeroReadback = ZeroReadbackEnabled && !_isWarp;
            if (!zeroReadback)
                _readback.TryReadback(_context!);
            var (outW, outH) = OutputSize(islandW, islandH, LowPowerMode, frostSpread >= 4.5);
            EnsureTarget(outW, outH);
            if (zeroReadback)
                zeroReadback = EnsureSharedTarget(outW, outH);

            bool hasPad = pad != null && padW >= 2 && padH >= 2 && pad.Length >= padW * padH;
            if (hasPad && (captureVersion == 0 || captureVersion != _lastPadVersion))
            {
                UploadPad(pad!, padW, padH);
                _lastPadVersion = captureVersion;
            }
            UploadField(surface);

            if (_target == null || _rtv == null || _constants == null || _context == null)
                return false;

            var data = BuildConstants(islandW, islandH, sourceIslandW, sourceIslandH, radius, surface, hasPad,
                dpi, sourceRadius, shiftX, shiftY, scaleX, scaleY, optics, liveInterior, frostSpread);
            WriteConstants(data);

            _context.OMSetRenderTargets(_rtv, null!);
            _context.RSSetViewport(0, 0, outW, outH, 0, 1);
            _context.IASetPrimitiveTopology(PrimitiveTopology.TriangleList);
            _context.VSSetShader(_vs);
            _context.PSSetShader(_ps);
            _context.PSSetConstantBuffer(0, _constants);
            _context.PSSetSampler(0, _sampler);
            if (hasPad && _padView != null) _context.PSSetShaderResource(0, _padView);
            else _context.PSUnsetShaderResource(0);
            if (_fieldView != null) _context.PSSetShaderResource(1, _fieldView);
            else _context.PSUnsetShaderResource(1);
            _context.Draw(3, 0);
            _context.PSUnsetShaderResource(0);
            _context.PSUnsetShaderResource(1);
            _context.OMSetRenderTargets(Array.Empty<ID3D11RenderTargetView>(), null);

            if (zeroReadback && _sharedTarget != null && _sharedHandle != IntPtr.Zero)
            {
                _context.CopySubresourceRegion(_sharedTarget, 0, 0, 0, 0, _target, 0, new Box(0, 0, 0, outW, outH, 1));
                _context.Flush();
                UsedZeroReadback = true;
                return true;
            }

            if (!_readback.TryEnqueueCopy(_context, _target, outW, outH, started, geometry, liveInterior))
            {
                Skipped = true;
                return true;
            }

            _context.Flush();
            return true;
        }
        catch (SharpGenException)
        {
            _lost = true;
            return false;
        }
    }

    public GlassPixels? PollFrame()
    {
        if (_context == null || _lost || _disposed)
            return null;
        _readback.TryReadback(_context);
        return _readback.TakeFrame();
    }

    GlassGpuConstants BuildConstants(
        int islandW, int islandH, int sourceIslandW, int sourceIslandH,
        double radius, LiquidSurface? surface, bool hasPad,
        double dpi, double sourceRadius, double shiftX, double shiftY,
        double scaleX, double scaleY, LiquidOpticsFrame optics, bool liveInterior, double frostSpread) => new()
    {
        IslandW = islandW,
        IslandH = islandH,
        Radius = (float)(radius < 0 ? Math.Min(islandW, islandH) * 0.5 : radius),
        Pad = LiquidRefraction.DefaultPad,
        SrcW = hasPad ? sourceIslandW : islandW,
        SrcH = hasPad ? sourceIslandH : islandH,
        SrcPadW = hasPad ? _padW : 1,
        SrcPadH = hasPad ? _padH : 1,
        FieldCols = surface?.Columns ?? 0,
        FieldRows = surface?.Rows ?? 0,
        HasPad = hasPad ? 1 : 0,
        HasField = surface != null && surface.Columns > 0 ? 1 : 0,
        RimWidth = (float)Core.Geometry.IslandOutline.RimWidthDip,
        Chromatic = (float)LiquidRefraction.Chromatic,
        HeightWarp = (float)LiquidRefraction.HeightWarp,
        SlopeWarp = (float)LiquidRefraction.SlopeWarp,
        Dpi = (float)dpi,
        SrcRadius = (float)sourceRadius,
        ShiftX = (float)shiftX,
        ShiftY = (float)shiftY,
        ScaleX = (float)scaleX,
        ScaleY = (float)scaleY,
        LagX = (float)optics.LagX,
        LagY = (float)optics.LagY,
        LagScaleX = optics.IsActive ? (float)optics.LagScaleX : 1,
        LagScaleY = optics.IsActive ? (float)optics.LagScaleY : 1,
        InteriorGain = optics.IsActive ? (float)optics.Strength : 0,
        InteriorWarp = (float)LiquidOptics.InteriorSlopeWarp,
        InteriorLive = liveInterior ? 1 : 0,
        LensMagnification = (float)WaterLens.Magnification,
        LensBlendStart = (float)WaterLens.BlendStartBands,
        LensBlendEnd = (float)WaterLens.BlendEndBands,
        InnerAlpha = (float)LiquidRefraction.InnerAlpha,
        StaticInterior = (float)LiquidOptics.StaticStrength,
        FrostSpread = (float)frostSpread
    };

    void WriteConstants(in GlassGpuConstants data)
    {
        MappedSubresource mapped = _context!.Map(_constants!, 0, MapMode.WriteDiscard, MapFlags.None);
        try { Marshal.StructureToPtr(data, mapped.DataPointer, false); }
        finally { _context.Unmap(_constants, 0); }
    }

    void EnsureTarget(int width, int height)
    {
        if (_target != null && _outW >= width && _outH >= height)
            return;
        DisposeTarget();
        _outW = ((width + 63) / 64) * 64;
        _outH = ((height + 63) / 64) * 64;
        var desc = new Texture2DDescription
        {
            Width = (uint)_outW,
            Height = (uint)_outH,
            MipLevels = 1,
            ArraySize = 1,
            Format = Format.B8G8R8A8_UNorm,
            SampleDescription = new SampleDescription(1, 0),
            Usage = ResourceUsage.Default,
            BindFlags = BindFlags.RenderTarget | BindFlags.ShaderResource
        };
        _target = _device!.CreateTexture2D(desc);
        _rtv = _device.CreateRenderTargetView(_target);
        _readback.Allocate(_device, desc);
    }

    void UploadPad(int[] pad, int width, int height)
    {
        if (_padTex == null || _padW < width || _padH < height)
        {
            _padView?.Dispose();
            _padTex?.Dispose();
            _padW = ((width + 63) / 64) * 64;
            _padH = ((height + 63) / 64) * 64;
            _padTex = _device!.CreateTexture2D(new Texture2DDescription
            {
                Width = (uint)_padW,
                Height = (uint)_padH,
                MipLevels = 1,
                ArraySize = 1,
                Format = Format.B8G8R8A8_UNorm,
                SampleDescription = new SampleDescription(1, 0),
                Usage = ResourceUsage.Default,
                BindFlags = BindFlags.ShaderResource
            });
            _padView = _device.CreateShaderResourceView(_padTex);
        }

        if (_padUpload.Length < _padW * _padH) _padUpload = new int[_padW * _padH];
        Array.Clear(_padUpload, 0, _padW * _padH);
        for (int y = 0; y < height; y++)
            Array.Copy(pad, y * width, _padUpload, y * _padW, width);
        unsafe
        {
            fixed (int* src = _padUpload)
                _context!.UpdateSubresource(_padTex, 0, new Box(0, 0, 0, _padW, _padH, 1), (IntPtr)src, (uint)(_padW * 4), 0);
        }
    }

    void UploadField(LiquidSurface? surface)
    {
        if (surface == null || surface.Columns < 1 || surface.Rows < 1)
            return;

        int cols = surface.Columns;
        int rows = surface.Rows;
        if (_fieldTex == null || _fieldW != cols || _fieldH != rows)
        {
            _fieldView?.Dispose();
            _fieldTex?.Dispose();
            _fieldW = cols;
            _fieldH = rows;
            _fieldTex = _device!.CreateTexture2D(new Texture2DDescription
            {
                Width = (uint)cols,
                Height = (uint)rows,
                MipLevels = 1,
                ArraySize = 1,
                Format = Format.R32_Float,
                SampleDescription = new SampleDescription(1, 0),
                Usage = ResourceUsage.Default,
                BindFlags = BindFlags.ShaderResource
            });
            _fieldView = _device.CreateShaderResourceView(_fieldTex);
        }

        if (_heights.Length < cols * rows) _heights = new float[cols * rows];
        surface.CopyHeights(_heights);
        unsafe
        {
            fixed (float* src = _heights)
                _context!.UpdateSubresource(_fieldTex, 0, null, (IntPtr)src, (uint)(cols * 4), 0);
        }
    }

    static (int Width, int Height) OutputSize(int width, int height, bool lowPower, bool frostedAcrylic)
    {
        // 奶油磨砂模式降采样至 320px：配合 13-tap 着色与 Fant 放大更顺滑，且核显着色量降至 1/10。
        int cap = frostedAcrylic ? 320 : GlassWork.GpuOutputCap(lowPower);
        double scale = Math.Min(1, cap / (double)Math.Max(width, height));
        return (Math.Max(8, (int)Math.Round(width * scale)), Math.Max(8, (int)Math.Round(height * scale)));
    }

    bool EnsureSharedTarget(int width, int height)
    {
        if (_sharedTarget != null && _sharedW == width && _sharedH == height && _sharedHandle != IntPtr.Zero)
            return true;
        DisposeSharedTarget();
        try
        {
            var desc = new Texture2DDescription
            {
                Width = (uint)width,
                Height = (uint)height,
                MipLevels = 1,
                ArraySize = 1,
                Format = Format.B8G8R8A8_UNorm,
                SampleDescription = new SampleDescription(1, 0),
                Usage = ResourceUsage.Default,
                BindFlags = BindFlags.RenderTarget | BindFlags.ShaderResource,
                MiscFlags = ResourceOptionFlags.Shared
            };
            _sharedTarget = _device!.CreateTexture2D(desc);
            using var res = _sharedTarget.QueryInterface<IDXGIResource>();
            _sharedHandle = res.SharedHandle;
            _sharedW = width;
            _sharedH = height;
            return _sharedHandle != IntPtr.Zero;
        }
        catch
        {
            DisposeSharedTarget();
            return false;
        }
    }

    void DisposeSharedTarget()
    {
        _sharedTarget?.Dispose();
        _sharedTarget = null;
        _sharedHandle = IntPtr.Zero;
        _sharedW = _sharedH = 0;
    }

    void DisposeTarget()
    {
        DisposeSharedTarget();
        _rtv?.Dispose();
        _target?.Dispose();
        _readback.ReleaseTextures();
        _rtv = null;
        _target = null;
        _outW = _outH = 0;
    }

    public void Dispose()
    {
        _disposed = true;
        _lost = true;
        _readback.Dispose();
        DisposeTarget();
        _padView?.Dispose();
        _padTex?.Dispose();
        _fieldView?.Dispose();
        _fieldTex?.Dispose();
        _constants?.Dispose();
        _sampler?.Dispose();
        _ps?.Dispose();
        _vs?.Dispose();
        _context?.Dispose();
        _device?.Dispose();
        _padView = null;
        _padTex = null;
        _fieldView = null;
        _fieldTex = null;
        _constants = null;
        _sampler = null;
        _ps = null;
        _vs = null;
        _context = null;
        _device = null;
    }
}
