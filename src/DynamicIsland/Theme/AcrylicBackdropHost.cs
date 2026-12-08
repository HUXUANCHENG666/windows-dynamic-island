using System.Runtime.InteropServices;
using System.Windows.Interop;
using DynamicIsland.Native;

namespace DynamicIsland.Visuals;

/// <summary>
/// 方案 1：Windows 原生 DWM Acrylic 毛玻璃伴生底层窗口。
/// 通过 DwmExtendFrameIntoClientArea(-1) + 透明黑刷（Sheet of Glass）+ SetWindowCompositionAttribute(Acrylic)
/// + SetWindowRgn 精确圆角裁剪，在主窗口正下方呈现真实零截屏、零回读的系统级磨砂毛玻璃。
/// </summary>
internal sealed class AcrylicBackdropHost : IDisposable
{
    const int WCA_ACCENT_POLICY = 19;
    const int ACCENT_DISABLED = 0;
    const int ACCENT_ENABLE_ACRYLICBLURBEHIND = 4;
    const int DWMWA_WINDOW_CORNER_PREFERENCE = 33;
    const int DWMWCP_DONOTROUND = 1;
    const int WS_POPUP = unchecked((int)0x80000000);
    const int SWP_HIDEWINDOW = 0x0080;
    const int WM_ERASEBKGND = 0x0014;
    const int WM_PAINT = 0x000F;
    const int BLACK_BRUSH = 4;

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

        if (sizeChanged)
        {
            IntPtr rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, diam, diam);
            if (rgn != IntPtr.Zero)
            {
                if (SetWindowRgn(hwnd, rgn, true) == 0)
                    DeleteObject(rgn);
            }
            _lastW = width;
            _lastH = height;
            _lastDiam = diam;
        }

        if (!_visible || sizeChanged || posChanged)
        {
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
        _source.AddHook(WndProc);

        IntPtr hwnd = _source.Handle;
        // 1. 禁用 Win11 默认 8px 圆角和矩形阴影，完全交给 SetWindowRgn 裁成精确胶囊。
        int cornerPref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref cornerPref, sizeof(int));

        // 2. 将 DWM 玻璃帧扩展到整个客户区（Sheet of Glass），此时客户区纯黑(0,0,0)即全透明玻璃。
        var margins = new Margins { Left = -1, Right = -1, Top = -1, Bottom = -1 };
        DwmExtendFrameIntoClientArea(hwnd, ref margins);

        // 3. 启用系统级 Acrylic 实时模糊（柔和 36% 暗冷色通透磨砂，无矩形边框）。
        ApplyAcrylic(hwnd, enable: true);
    }

    IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WM_ERASEBKGND)
        {
            if (GetClientRect(hwnd, out var rc))
                FillRect(wParam, ref rc, GetStockObject(BLACK_BRUSH));
            handled = true;
            return (IntPtr)1;
        }

        if (msg == WM_PAINT)
        {
            IntPtr hdc = BeginPaint(hwnd, out var ps);
            if (hdc != IntPtr.Zero)
            {
                FillRect(hdc, ref ps.rcPaint, GetStockObject(BLACK_BRUSH));
                EndPaint(hwnd, ref ps);
            }
            handled = true;
            return IntPtr.Zero;
        }

        return IntPtr.Zero;
    }

    static void ApplyAcrylic(IntPtr hwnd, bool enable)
    {
        if (hwnd == IntPtr.Zero)
            return;
        var accent = new AccentPolicy
        {
            AccentState = enable ? ACCENT_ENABLE_ACRYLICBLURBEHIND : ACCENT_DISABLED,
            // AccentFlags = 0：不绘制矩形系统边框，只保留纯毛玻璃模糊层。
            AccentFlags = 0,
            // AABBGGRR: 0x5C (~36% 不透明) 柔和冷暗毛玻璃底色，让背后色彩清晰柔化透出。
            GradientColor = enable ? unchecked((int)0x5C1A1410) : 0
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
            _source.RemoveHook(WndProc);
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

    [StructLayout(LayoutKind.Sequential)]
    struct Margins
    {
        public int Left, Right, Top, Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct PaintStruct
    {
        public IntPtr hdc;
        public int fErase;
        public NativeMethods.RECT rcPaint;
        public int fRestore;
        public int fIncUpdate;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 32)]
        public byte[] rgbReserved;
    }

    [DllImport("user32.dll")]
    static extern int SetWindowCompositionAttribute(IntPtr hwnd, ref WindowCompositionAttributeData data);

    [DllImport("dwmapi.dll")]
    static extern int DwmExtendFrameIntoClientArea(IntPtr hWnd, ref Margins pMarInset);

    [DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

    [DllImport("gdi32.dll")]
    static extern IntPtr CreateRoundRectRgn(int x1, int y1, int x2, int y2, int cx, int cy);

    [DllImport("user32.dll")]
    static extern int SetWindowRgn(IntPtr hWnd, IntPtr hRgn, [MarshalAs(UnmanagedType.Bool)] bool bRedraw);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool DeleteObject(IntPtr hObject);

    [DllImport("gdi32.dll")]
    static extern IntPtr GetStockObject(int fnObject);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool GetClientRect(IntPtr hWnd, out NativeMethods.RECT lpRect);

    [DllImport("user32.dll")]
    static extern int FillRect(IntPtr hDC, ref NativeMethods.RECT lprc, IntPtr hbr);

    [DllImport("user32.dll")]
    static extern IntPtr BeginPaint(IntPtr hwnd, out PaintStruct lpPaint);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool EndPaint(IntPtr hWnd, ref PaintStruct lpPaint);
}
