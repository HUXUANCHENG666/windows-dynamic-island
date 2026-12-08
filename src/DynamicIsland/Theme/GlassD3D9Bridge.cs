using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using Vortice.Direct3D9;

namespace DynamicIsland.Visuals;

/// <summary>
/// 方案 2 零回读呈现桥：在 UI 线程通过 D3D9Ex 打开 D3D11 的 GPU SharedHandle 纹理并绑定到 WPF D3DImage。
/// 渲染像素全程停留在显存中，彻底省去 Staging 拷贝、CPU Map、MemoryCopy 与 WriteableBitmap.WritePixels。
/// 若本机驱动不支持共享纹理（如 WARP 或远程桌面），自动返回 false 由上层平滑退回原有回读路径。
/// </summary>
internal sealed class GlassD3D9Bridge : IDisposable
{
    IDirect3D9Ex? _d3d9;
    IDirect3DDevice9Ex? _device;
    IDirect3DTexture9? _sharedTex;
    IDirect3DSurface9? _sharedSurface;
    D3DImage? _image;
    IntPtr _boundHandle;
    int _boundW, _boundH;
    bool _failed;
    bool _disposed;

    public ImageSource? Image => _image;
    public bool IsSupported => !_failed && !_disposed;

    public bool TryPresent(IntPtr sharedHandle, int width, int height)
    {
        if (_disposed || _failed || sharedHandle == IntPtr.Zero || width < 8 || height < 8)
            return false;

        try
        {
            if (!EnsureDevice())
                return false;

            if (_boundHandle != sharedHandle || _boundW != width || _boundH != height || _sharedSurface == null)
            {
                ReleaseSurface();
                IntPtr handle = sharedHandle;
                _sharedTex = _device!.CreateTexture((uint)width, (uint)height, 1, Usage.RenderTarget, Format.A8R8G8B8, Pool.Default, ref handle);
                _sharedSurface = _sharedTex.GetSurfaceLevel(0);
                _boundHandle = sharedHandle;
                _boundW = width;
                _boundH = height;
                _image ??= new D3DImage();
                _image.Lock();
                try
                {
                    _image.SetBackBuffer(D3DResourceType.IDirect3DSurface9, _sharedSurface.NativePointer, enableSoftwareFallback: true);
                }
                finally
                {
                    _image.Unlock();
                }
            }

            if (_image == null || !_image.IsFrontBufferAvailable)
                return false;

            _image.Lock();
            try
            {
                _image.AddDirtyRect(new Int32Rect(0, 0, width, height));
            }
            finally
            {
                _image.Unlock();
            }
            return true;
        }
        catch
        {
            ReleaseSurface();
            _failed = true;
            return false;
        }
    }

    public void Clear()
    {
        ReleaseSurface();
    }

    bool EnsureDevice()
    {
        if (_device != null)
            return true;
        try
        {
            if (D3D9.Direct3DCreate9Ex(out _d3d9).Failure || _d3d9 == null)
            {
                _failed = true;
                return false;
            }

            var present = new PresentParameters
            {
                Windowed = true,
                SwapEffect = SwapEffect.Discard,
                DeviceWindowHandle = GetDesktopWindow(),
                PresentationInterval = PresentInterval.Immediate,
                BackBufferFormat = Format.Unknown,
                BackBufferWidth = 1,
                BackBufferHeight = 1
            };
            _device = _d3d9.CreateDeviceEx(
                0,
                DeviceType.Hardware,
                IntPtr.Zero,
                CreateFlags.HardwareVertexProcessing | CreateFlags.Multithreaded | CreateFlags.FpuPreserve,
                present);
            return _device != null;
        }
        catch
        {
            DisposeDevice();
            _failed = true;
            return false;
        }
    }

    void ReleaseSurface()
    {
        if (_image != null)
        {
            try
            {
                _image.Lock();
                try { _image.SetBackBuffer(D3DResourceType.IDirect3DSurface9, IntPtr.Zero); }
                finally { _image.Unlock(); }
            }
            catch { }
        }
        _sharedSurface?.Dispose();
        _sharedSurface = null;
        _sharedTex?.Dispose();
        _sharedTex = null;
        _boundHandle = IntPtr.Zero;
        _boundW = _boundH = 0;
    }

    void DisposeDevice()
    {
        ReleaseSurface();
        _device?.Dispose();
        _device = null;
        _d3d9?.Dispose();
        _d3d9 = null;
    }

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        DisposeDevice();
        _image = null;
    }

    [DllImport("user32.dll")]
    static extern IntPtr GetDesktopWindow();
}
