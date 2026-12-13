using System.Windows.Interop;
using DynamicIsland.Core.Island;
using DynamicIsland.Native;
using DynamicIsland.Shell;

namespace DynamicIsland.Services;

/// <summary>
/// 轻量系统托盘图标：不再在任务栏附近弹出独立黑菜单窗口，
/// 左键切换展开灵动岛，右键直接从灵动岛本体展开主题同步的快捷菜单。
/// </summary>
sealed class TrayController : IDisposable
{
    readonly IIslandShellActions _shell;
    readonly HwndSource _source;
    IntPtr _icon;
    bool _added;
    long _openedAt = -1;

    public TrayController(IIslandShellActions shell)
    {
        _shell = shell;
        var parameters = new HwndSourceParameters("DynamicIsland.Tray")
        {
            Width = 0,
            Height = 0,
            PositionX = 0,
            PositionY = 0,
            WindowStyle = unchecked((int)0x80000000),
            ExtendedWindowStyle = NativeMethods.WS_EX_TOOLWINDOW
        };
        _source = new HwndSource(parameters);
        _source.AddHook(WndProc);
        _icon = LoadIcon();
        AddIcon("灵动岛");
    }

    public void SetTooltip(string text)
    {
        if (!_added)
            return;
        if (text.Length > 127)
            text = text[..127];
        var data = BaseData();
        data.uFlags = (int)NativeMethods.NIF_TIP;
        data.szTip = text;
        NativeMethods.Shell_NotifyIcon(NativeMethods.NIM_MODIFY, ref data);
    }

    IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == NativeMethods.WM_CONTEXTMENU || msg == NativeMethods.WM_RBUTTONUP)
        {
            OpenIslandMenu();
            handled = true;
            return IntPtr.Zero;
        }

        if (msg != NativeMethods.WM_TRAY)
            return IntPtr.Zero;
        switch (TrayMenuEvents.Decode(lParam.ToInt64()))
        {
            case TrayPointerAction.OpenMenu:
                OpenIslandMenu();
                handled = true;
                break;
            case TrayPointerAction.Primary:
                _shell.TrayClick();
                handled = true;
                break;
        }

        return IntPtr.Zero;
    }

    void OpenIslandMenu()
    {
        long now = Environment.TickCount64;
        if (!TrayMenuEvents.ShouldOpen(_openedAt < 0 ? -1 : now - _openedAt))
            return;
        _openedAt = now;
        _shell.OpenQuickMenu();
    }

    void AddIcon(string tip)
    {
        var data = BaseData();
        data.uFlags = (int)(NativeMethods.NIF_MESSAGE | NativeMethods.NIF_TIP | (_icon != IntPtr.Zero ? NativeMethods.NIF_ICON : 0));
        data.uCallbackMessage = NativeMethods.WM_TRAY;
        data.hIcon = _icon;
        data.szTip = tip;
        _added = NativeMethods.Shell_NotifyIcon(NativeMethods.NIM_ADD, ref data);
    }

    NativeMethods.NOTIFYICONDATA BaseData() => new()
    {
        cbSize = MarshalSize(),
        hWnd = _source.Handle,
        uID = 1
    };

    static int MarshalSize() => System.Runtime.InteropServices.Marshal.SizeOf<NativeMethods.NOTIFYICONDATA>();

    static IntPtr LoadIcon()
    {
        var path = Environment.ProcessPath;
        if (string.IsNullOrWhiteSpace(path))
            return IntPtr.Zero;
        NativeMethods.ExtractIconEx(path, 0, out var large, out var small, 1);
        if (small != IntPtr.Zero && large != IntPtr.Zero)
            NativeMethods.DestroyIcon(large);
        return small != IntPtr.Zero ? small : large;
    }

    public void Dispose()
    {
        if (_added)
        {
            var data = BaseData();
            NativeMethods.Shell_NotifyIcon(NativeMethods.NIM_DELETE, ref data);
            _added = false;
        }

        if (_icon != IntPtr.Zero)
        {
            NativeMethods.DestroyIcon(_icon);
            _icon = IntPtr.Zero;
        }

        _source.Dispose();
    }
}
