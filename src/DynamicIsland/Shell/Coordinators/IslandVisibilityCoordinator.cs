using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Native;
using DynamicIsland.Services;

namespace DynamicIsland.Shell.Coordinators;

/// <summary>
/// 管理全屏遮挡判定、隐身模式、隐藏进程名单、置顶重申与窗口扩展样式。
/// </summary>
internal sealed class IslandVisibilityCoordinator
{
    readonly IslandWindow _window;
    readonly AppSettings _settings;
    readonly IslandDirector _director;
    readonly FullscreenWatcher _watcher;
    readonly OcclusionLatch _occlusion = new();

    DispatcherTimer? _topmost;
    DispatcherTimer? _hideSweep;
    DispatcherTimer? _coverConfirm;
    bool _lastHide;

    public string? ForeignProcess { get; private set; }

    public IslandVisibilityCoordinator(
        IslandWindow window,
        AppSettings settings,
        IslandDirector director,
        FullscreenWatcher watcher)
    {
        _window = window;
        _settings = settings;
        _director = director;
        _watcher = watcher;
    }

    public void OnSourceInitialized(IntPtr hwnd)
    {
        ApplyChrome(hwnd);
        _watcher.Start(hwnd);
        EvaluateHide();

        _topmost = new DispatcherTimer { Interval = TimeSpan.FromSeconds(4) };
        _topmost.Tick += (_, _) => ReassertTopmost();
        _topmost.Start();

        // 兜底扫描：F11、独占全屏、DPI 变化、显示器热插拔都不一定产生 WinEvent。
        _hideSweep = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
        _hideSweep.Tick += (_, _) => EvaluateHide();
        _hideSweep.Start();
    }

    public void StopTimers()
    {
        _topmost?.Stop();
        _hideSweep?.Stop();
        DisarmCoverConfirm();
    }

    public void OnCheckHideMessage()
    {
        _watcher.MarkDelivered();
        EvaluateHide();
    }

    public void ToggleStealth()
    {
        _settings.Stealth = !_settings.Stealth;
        SettingsStore.Save(_settings);
        EvaluateHide();
    }

    public void ToggleListedProcess(string? process)
    {
        if (string.IsNullOrWhiteSpace(process))
            return;
        _settings.HideProcesses ??= new();
        HidePolicy.ToggleListed(_settings.HideProcesses, process);
        SettingsStore.Save(_settings);
        EvaluateHide();
    }

    public void EvaluateHide()
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        var monitor = IslandDragThrowCoordinator.ResolveMonitor(MonitorEnumerator.Enumerate(), _settings.MonitorDeviceName);
        if (monitor == null)
            return;

        var islandMonitor = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var sample = ForegroundProbe.Read(hwnd, islandMonitor);
        if (!string.IsNullOrWhiteSpace(sample.ProcessName))
            ForeignProcess = sample.ProcessName;

        _settings.HideProcesses ??= new();
        bool raw = FullscreenProbe.Covers(islandMonitor);
        var now = DateTime.UtcNow;
        bool covers = _occlusion.Observe(raw, now);
        if (raw && !covers)
            ArmCoverConfirm();
        else
            DisarmCoverConfirm();

        bool hide = HidePolicy.IsOccluded(
            new HideSignals(_settings.Stealth, sample.HasForeignWindow, sample.OnIslandMonitor, covers, sample.ProcessName),
            _settings.HideProcesses);

        if (hide != _lastHide)
        {
            _lastHide = hide;
            Log.Info($"occlude {hide} covers {covers} raw {raw} on {sample.OnIslandMonitor} proc {sample.ProcessName}");
        }

        if (hide && _window.CameraIsOpen)
            _window.ReleaseCamera(collapseUi: true);

        _director.SetOccluded(hide, DateTime.UtcNow);
        _window.Nudge();
    }

    public void ReassertTopmost()
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0,
            NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
    }

    public static void ApplyChrome(IntPtr hwnd)
    {
        long style = NativeMethods.GetWindowLongPtr(hwnd, NativeMethods.GWL_EXSTYLE).ToInt64();
        style |= NativeMethods.WS_EX_NOACTIVATE | NativeMethods.WS_EX_TOOLWINDOW | NativeMethods.WS_EX_TOPMOST;
        style &= ~NativeMethods.WS_EX_APPWINDOW;
        NativeMethods.SetWindowLongPtr(hwnd, NativeMethods.GWL_EXSTYLE, new IntPtr(style));
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0,
            NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_FRAMECHANGED);
    }

    void ArmCoverConfirm()
    {
        if (_coverConfirm != null)
            return;
        _coverConfirm = new DispatcherTimer { Interval = OcclusionLatch.EngageAfter + TimeSpan.FromMilliseconds(40) };
        _coverConfirm.Tick += (_, _) =>
        {
            DisarmCoverConfirm();
            EvaluateHide();
        };
        _coverConfirm.Start();
    }

    void DisarmCoverConfirm()
    {
        if (_coverConfirm == null)
            return;
        _coverConfirm.Stop();
        _coverConfirm = null;
    }
}
