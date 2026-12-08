using System.Runtime.InteropServices;
using System.Windows.Interop;
using DynamicIsland.Native;

namespace DynamicIsland.Visuals;

/// <summary>
/// 方案 1：Windows 原生 DWM Acrylic 毛玻璃伴生底层窗口。
/// 紧贴在灵动岛主窗口正下方、完全点击穿透且不抢焦点，按每帧胶囊物理像素矩形与圆角同步裁剪，
/// 零截屏、零 CPU 回读、核显几乎零负担，且在系统截屏/录屏中保持可见。
/// </summary>
internal sealed class AcrylicBackdropHost : IDisposable
{
    const int WCA_ACCENT_POLICY = 19;
    const int ACCENT_DISABLED = 0;
    const int ACCENT_ENABLE_ACRYLICBLURBEHIND = 4;
    const int WS_POPUP = unchecked((int)0x80000000);
    const int SWP_HIDEWINDOW = 0x0080;

    HwndSource? _source;
    bool _visible;
    int _lastLeft, _lastTop, _lastW, _lastH, _lastDiam;
    bool _disposed;

    public void Update(IntPtr ownerHwnd, int left, int top, int width, int height, double radiusPx, bool show)
    {
        if (_disposed || ownerHwnd == IntPtr.Zero || !show || width < 8 || height < 8)
        {
            Hide();
            return;
        }

        EnsureCreated();
        if (_source == null || _source.Handle == IntPtr.Zero)
            return;

        IntPtr hwnd = _source.Handle;
        int diam = Math.Clamp((int)Math.Round(radiusPx * 2), 2, Math.Min(width, height));

        bool sizeChanged = width != _lastW || height != _lastH || diam != _lastDiam;
        bool posChanged = left != _lastLeft || top != _lastTop;

        if (!_visible || sizeChanged || posChanged)
        {
            // 始终紧跟在 IslandWindow 正后方（Z 序），确保 WPF 矢量高光描边与文字叠在毛玻璃之上。
            NativeMethods.SetWindowPos(
                hwnd,
                ownerHwnd,
                left,
                top,
                width,
                height,
                NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_SHOWWINDOW);
            _lastLeft = left;
            _lastTop = top;
            _visible = true;
        }

        if (sizeChanged)
        {
            IntPtr rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, diam, diam);
            if (rgn != IntPtr.Zero)
            {
                // SetWindowRgn 成功后系统接管 HRGN 所有权；失败才需手动 DeleteObject。
                if (SetWindowRgn(hwnd, rgn, true) == 0)
                    DeleteObject(rgn);
            }
            _lastW = width;
            _lastH = height;
            _lastDiam = diam;
        }
    }

    public void Hide()
    {
        if (!_visible || _source == null || _source.Handle == IntPtr.Zero)
            return;
        NativeMethods.SetWindowPos(
            _source.Handle,
            IntPtr.Zero,
            0, 0, 0, 0,
            NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE | SWP_HIDEWINDOW);
        _visible = false;
    }

    void EnsureCreated()
    {
        if (_source != null)
            return;

        var parameters = new HwndSourceParameters("DynamicIsland.AcrylicBackdrop")
        {
            Width = 1,
            Height = 1,
            PositionX = -32000,
            PositionY = -32000,
            WindowStyle = WS_POPUP,
            ExtendedWindowStyle = NativeMethods.WS_EX_TOOLWINDOW
                | NativeMethods.WS_EX_NOACTIVATE
                | NativeMethods.WS_EX_TRANSPARENT
                | NativeMethods.WS_EX_TOPMOST
        };
        _source = new HwndSource(parameters);
        ApplyAcrylic(_source.Handle, enable: true);
    }

    static void ApplyAcrylic(IntPtr hwnd, bool enable)
    {
        if (hwnd == IntPtr.Zero)
            return;
        var accent = new AccentPolicy
        {
            AccentState = enable ? ACCENT_ENABLE_ACRYLICBLURBEHIND : ACCENT_DISABLED,
            AccentFlags = enable ? 2 : 0,
            // AABBGGRR: 半透冷暗毛玻璃底色，深浅壁纸下白字都清晰且不发灰。
            GradientColor = enable ? unchecked((int)0xA414100C) : 0
        };
        int size = Marshal.SizeOf<AccentPolicy>();
        IntPtr ptr = Marshal.AllocHGlobal(size);
        try
        {
            Marshal.StructureToPtr(accent, ptr, false);
            var data = new WindowCompositionAttributeData
            {
                Attribute = WCA_ACCENT_POLICY,
                SizeOfData = size,
                Data = ptr
            };
            SetWindowCompositionAttribute(hwnd, ref data);
        }
        finally
        {
            Marshal.FreeHGlobal(ptr);
        }
    }

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        Hide();
        if (_source != null)
        {
            ApplyAcrylic(_source.Handle, enable: false);
            _source.Dispose();
            _source = null;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct AccentPolicy
    {
        public int AccentState;
        public int AccentFlags;
        public int GradientColor;
        public int AnimationId;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct WindowCompositionAttributeData
    {
        public int Attribute;
        public IntPtr Data;
        public int SizeOfData;
    }

    [DllImport("user32.dll")]
    static extern int SetWindowCompositionAttribute(IntPtr hwnd, ref WindowCompositionAttributeData data);

    [DllImport("gdi32.dll")]
    static extern IntPtr CreateRoundRectRgn(int x1, int y1, int x2, int y2, int cx, int cy);

    [DllImport("user32.dll")]
    static extern int SetWindowRgn(IntPtr hWnd, IntPtr hRgn, [MarshalAs(UnmanagedType.Bool)] bool bRedraw);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool DeleteObject(IntPtr hObject);
}
