using System.Diagnostics;
using System.Windows;
using System.Windows.Interop;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Native;
using DynamicIsland.Services;

namespace DynamicIsland.Shell.Coordinators;

/// <summary>
/// 管理窗口的多屏定位、八向停靠吸附、鼠标拖拽跟踪、松手甩出（Throw）与平滑归位（Glide）。
/// </summary>
internal sealed class IslandDragThrowCoordinator
{
    readonly IslandWindow _window;
    readonly AppSettings _settings;
    readonly IslandDirector _director;
    readonly IslandAnimator _animator;

    readonly List<ThrowMath.DragSample> _dragSamples = new();
    readonly Stopwatch _dragClock = Stopwatch.StartNew();

    bool _positioning;
    bool _dragArmed;
    bool _dragging;
    bool _throwActive;
    ThrowMath.Body _throwBody;
    PixelRect _throwWork;
    double _throwHalfW;
    double _throwHalfH;
    double _throwOffsetX;
    double _throwOffsetY;
    bool _gliding;
    double _glideFromX;
    double _glideFromY;
    double _glideToX;
    double _glideToY;
    double _glideElapsed;
    bool _eatClick;
    PointerKind _dragPointerKind = PointerKind.Mouse;
    bool _longPressEligible;
    bool _touchSwipeMode;
    TouchSwipeAction _pendingSwipe;
    NativeMethods.POINT _pressCursor;
    int _pressX;
    int _pressY;
    PixelRect _placed;

    public DockAnchor Anchor { get; private set; } = DockAnchor.TopCenter;
    public IslandOrientation Orientation { get; private set; } = IslandOrientation.Horizontal;
    public bool IsDragArmed => _dragArmed;
    public bool IsDragging => _dragging;
    public bool IsThrowActive => _throwActive;
    public bool IsGliding => _gliding;
    public bool IsMoving => _dragging || _throwActive || _gliding;

    public IslandDragThrowCoordinator(
        IslandWindow window,
        AppSettings settings,
        IslandDirector director,
        IslandAnimator animator)
    {
        _window = window;
        _settings = settings;
        _director = director;
        _animator = animator;
    }

    public bool ConsumePreviewMouseUp()
    {
        if (!_dragging && !_eatClick)
            return false;
        _eatClick = false;
        return true;
    }

    public void StepMotion(double dt)
    {
        if (_gliding)
            StepGlide(dt);
        else if (_throwActive)
            StepThrow(dt);
        else if (_dragging)
            MoveWhileDragging();
    }

    public (double Vx, double Vy) LiquidVelocity()
    {
        double dpi = Math.Max(0.5, _window.CurrentDpi());
        if (_dragging && _dragSamples.Count >= 2)
        {
            var (vx, vy) = ThrowMath.Velocity(_dragSamples);
            return (vx / dpi, vy / dpi);
        }

        if (_throwActive)
            return (_throwBody.Vx / dpi, _throwBody.Vy / dpi);

        if (_gliding)
        {
            const double duration = 0.26;
            if (_glideElapsed >= duration)
                return (0, 0);
            return ((_glideToX - _glideFromX) / (duration * dpi), (_glideToY - _glideFromY) / (duration * dpi));
        }

        return (0, 0);
    }

    public void SetDockAnchor(DockAnchor anchor)
    {
        var monitor = ResolveMonitor(MonitorEnumerator.Enumerate(), _settings.MonitorDeviceName);
        if (monitor == null)
            return;
        _settings.Docks ??= new();
        DockStore.Remember(_settings.Docks, monitor.DeviceName, anchor);
        SettingsStore.Save(_settings);
        _placed = default;
        Position();
        _animator.SetTarget(_director.Mode, _director.Expanded, _director.ShowAsDot, Orientation);
        _window.Nudge();
    }

    public void SelectMonitor(string? deviceName)
    {
        _settings.MonitorDeviceName = deviceName;
        SettingsStore.Save(_settings);
        Position();
    }

    public void Position()
    {
        if (_positioning || _dragging)
            return;
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero)
            return;

        var monitor = ResolveMonitor(MonitorEnumerator.Enumerate(), _settings.MonitorDeviceName);
        if (monitor == null)
            return;

        _settings.Docks ??= new();
        Anchor = DockStore.Recall(_settings.Docks, monitor.DeviceName);
        var orientation = Dock.OrientationOf(Anchor);
        var host = IslandMetrics.HostDip(orientation, AppearancePolicy.DefaultScale, _settings.LiveTranslateWidth, _settings.LiveTranslateHeight);
        _window.Width = host.Width;
        _window.Height = host.Height;
        if (orientation != Orientation)
        {
            Orientation = orientation;
            _window.ApplyOrientation(orientation == IslandOrientation.Vertical);
        }

        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        var work = WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());
        var pixels = WindowPlacement.ToPixels(_window.Width, _window.Height, monitor.DpiX, monitor.DpiY);
        var rect = SnapMath.Place(Anchor, work, pixels.Width, pixels.Height, monitorRect);
        if (rect == _placed)
            return;

        _positioning = true;
        try
        {
            _placed = rect;
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, rect.X, rect.Y, rect.Width, rect.Height,
                NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_SHOWWINDOW);
            Log.Info($"place {monitor.Label} {Anchor} @ {rect.X},{rect.Y} {rect.Width}x{rect.Height} dpi {monitor.DpiX}");
        }
        finally
        {
            _positioning = false;
        }
    }

    public void ArmDrag(PointerKind pointerKind = PointerKind.Mouse, bool allowLongPress = true)
    {
        if (!NativeMethods.GetCursorPos(out var point))
            return;
        Point local;
        try { local = _window.PointFromScreen(new Point(point.X, point.Y)); }
        catch { return; }
        if (!_window.HitPill(local))
            return;

        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return;

        _dragArmed = true;
        _dragging = false;
        _dragPointerKind = pointerKind;
        _longPressEligible = allowLongPress;
        _pendingSwipe = TouchSwipeAction.None;
        _touchSwipeMode = pointerKind == PointerKind.Touch
            && _director.Expanded
            && _director.Mode is not (IslandMode.Camera or IslandMode.LiveTranslate);
        _pressCursor = point;
        _pressX = rect.Left;
        _pressY = rect.Top;
        StopThrow();
        _dragSamples.Clear();
        _dragClock.Restart();
        _dragSamples.Add(new ThrowMath.DragSample(point.X, point.Y, 0));
        NativeMethods.SetCapture(hwnd);
        _window.SyncLoops();
    }

    public void CancelArm()
    {
        if (!_dragArmed || _dragging)
            return;
        _dragArmed = false;
        _longPressEligible = false;
        _touchSwipeMode = false;
        _pendingSwipe = TouchSwipeAction.None;
        NativeMethods.ReleaseCapture();
        _window.SyncLoops();
    }

    public bool CheckLongPress(Action onLongPress)
    {
        if (!_dragArmed || _dragging || !_longPressEligible || _pendingSwipe != TouchSwipeAction.None)
            return false;
        if (_dragClock.Elapsed < TouchPolicy.LongPressDuration)
            return false;
        if (NativeMethods.GetCursorPos(out var point))
        {
            double dpi = Math.Max(0.5, _window.CurrentDpi());
            double threshold = TouchPolicy.DragThresholdPixels(_dragPointerKind, dpi);
            int dx = point.X - _pressCursor.X;
            int dy = point.Y - _pressCursor.Y;
            if (dx * dx + dy * dy >= threshold * threshold)
                return false;
        }

        _dragArmed = false;
        _dragging = false;
        _longPressEligible = false;
        _touchSwipeMode = false;
        _eatClick = true;
        NativeMethods.ReleaseCapture();
        onLongPress();
        _window.SyncLoops();
        return true;
    }

    public void MoveWhileDragging()
    {
        if (!_dragArmed || !NativeMethods.GetCursorPos(out var point))
            return;
        int dx = point.X - _pressCursor.X;
        int dy = point.Y - _pressCursor.Y;
        double dpi = Math.Max(0.5, _window.CurrentDpi());
        double threshold = TouchPolicy.DragThresholdPixels(_dragPointerKind, dpi);
        if (!_dragging)
        {
            if (_touchSwipeMode)
            {
                double dxDip = dx / dpi;
                double dyDip = dy / dpi;
                var swipe = TouchPolicy.ClassifyExpandedSwipe(Anchor, _director.Mode, dxDip, dyDip, _dragClock.Elapsed.TotalSeconds);
                if (swipe != TouchSwipeAction.None)
                {
                    _pendingSwipe = swipe;
                    _longPressEligible = false;
                    return;
                }
                if (_pendingSwipe != TouchSwipeAction.None)
                    return;
                if (_dragClock.Elapsed.TotalSeconds < 0.36 && IsPotentialSwipeDirection(dxDip, dyDip))
                    return;
            }
            if (dx * dx + dy * dy < threshold * threshold)
                return;
            _longPressEligible = false;
        }
        _dragging = true;
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero)
            return;
        NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, _pressX + dx, _pressY + dy, 0, 0,
            NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        TrackDrag(point);
    }

    bool IsPotentialSwipeDirection(double dxDip, double dyDip)
    {
        double distSq = dxDip * dxDip + dyDip * dyDip;
        if (distSq > 72 * 72)
            return false;
        bool towardEdge = Anchor switch
        {
            DockAnchor.TopLeft or DockAnchor.TopCenter or DockAnchor.TopRight => dyDip < -6 && Math.Abs(dyDip) > Math.Abs(dxDip),
            DockAnchor.BottomLeft or DockAnchor.BottomCenter or DockAnchor.BottomRight => dyDip > 6 && Math.Abs(dyDip) > Math.Abs(dxDip),
            DockAnchor.LeftCenter => dxDip < -6 && Math.Abs(dxDip) > Math.Abs(dyDip),
            DockAnchor.RightCenter => dxDip > 6 && Math.Abs(dxDip) > Math.Abs(dyDip),
            _ => false
        };
        if (towardEdge)
            return true;
        return _director.Mode == IslandMode.Media && Math.Abs(dxDip) > 8 && Math.Abs(dxDip) > Math.Abs(dyDip) * 1.4;
    }

    public void FinishDrag(Action onPillClick, Action<TouchSwipeAction>? onTouchSwipe = null)
    {
        bool dragged = _dragging;
        var swipe = _pendingSwipe;
        _dragArmed = false;
        _dragging = false;
        _longPressEligible = false;
        _touchSwipeMode = false;
        _pendingSwipe = TouchSwipeAction.None;
        NativeMethods.ReleaseCapture();
        if (swipe != TouchSwipeAction.None)
        {
            _eatClick = true;
            _window.SyncLoops();
            onTouchSwipe?.Invoke(swipe);
            return;
        }
        if (!dragged)
        {
            _window.SyncLoops();
            if (NativeMethods.GetCursorPos(out var point))
            {
                try
                {
                    if (_window.HitPill(_window.PointFromScreen(new Point(point.X, point.Y))))
                        onPillClick();
                }
                catch
                {
                    // Ignore a hit-test during a DPI change.
                }
            }
            return;
        }

        _eatClick = true;
        if (NativeMethods.GetCursorPos(out var end))
            TrackDrag(end);
        var (vx, vy) = ThrowMath.Velocity(_dragSamples);
        if (ThrowMath.ShouldLaunch(vx, vy) && BeginThrow(vx, vy))
            return;
        SnapFromCursor();
    }

    public static MonitorDesc? ResolveMonitor(IReadOnlyList<MonitorDesc> monitors, string? deviceName)
    {
        MonitorDesc? monitor = null;
        if (!string.IsNullOrWhiteSpace(deviceName))
        {
            monitor = monitors.FirstOrDefault(item =>
                string.Equals(item.DeviceName, deviceName, StringComparison.OrdinalIgnoreCase));
        }

        return monitor ?? monitors.FirstOrDefault(item => item.IsPrimary) ?? monitors.FirstOrDefault();
    }

    void TrackDrag(NativeMethods.POINT point)
    {
        double now = _dragClock.Elapsed.TotalSeconds;
        _dragSamples.Add(new ThrowMath.DragSample(point.X, point.Y, now));
        while (_dragSamples.Count > 2 && now - _dragSamples[0].Seconds > 0.35)
            _dragSamples.RemoveAt(0);
    }

    void SnapFromCursor()
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return;
        if (_window.PillHost.ActualWidth < 1 && NativeMethods.GetCursorPos(out var point))
        {
            SnapAt(point.X, point.Y);
            return;
        }

        var center = IslandCenter(rect);
        SnapAt(center.X, center.Y);
    }

    void SnapAt(int cx, int cy)
    {
        var monitors = MonitorEnumerator.Enumerate();
        var monitor = monitors.FirstOrDefault(item => item.X <= cx && cx < item.X + item.Width && item.Y <= cy && cy < item.Y + item.Height)
            ?? monitors.FirstOrDefault(item => item.IsPrimary)
            ?? monitors.FirstOrDefault();
        if (monitor == null)
            return;

        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        var work = WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());
        int inset = (int)Math.Round(56 * (monitor.DpiX / 96.0));
        var anchor = SnapMath.Nearest(cx, cy, work, inset);
        _settings.Docks ??= new();
        DockStore.Remember(_settings.Docks, monitor.DeviceName, anchor);
        _settings.MonitorDeviceName = monitor.IsPrimary ? null : monitor.DeviceName;
        SettingsStore.Save(_settings);
        _dragging = false;

        var hwnd = new WindowInteropHelper(_window).Handle;
        NativeMethods.RECT from = default;
        bool glide = hwnd != IntPtr.Zero && NativeMethods.GetWindowRect(hwnd, out from);
        _placed = default;
        Position();
        if (!glide || hwnd == IntPtr.Zero)
        {
            _window.EvaluateHide();
            _window.SyncLoops();
            return;
        }

        NativeMethods.GetWindowRect(hwnd, out var to);
        if (to.Left != from.Left || to.Top != from.Top)
        {
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, from.Left, from.Top, 0, 0,
                NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
            BeginGlide(from.Left, from.Top, to.Left, to.Top);
        }

        _window.EvaluateHide();
        _window.SyncLoops();
    }

    (int X, int Y) IslandCenter(NativeMethods.RECT rect)
    {
        double dpi = Math.Max(0.5, _window.CurrentDpi());
        double left = System.Windows.Controls.Canvas.GetLeft(_window.PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(_window.PillHost);
        if (double.IsNaN(left)) left = 0;
        if (double.IsNaN(top)) top = 0;
        if (_window.PillHost.ActualWidth < 1 || _window.PillHost.ActualHeight < 1)
            return ((rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2);
        return (
            rect.Left + (int)Math.Round((left + _window.PillHost.ActualWidth / 2.0) * dpi),
            rect.Top + (int)Math.Round((top + _window.PillHost.ActualHeight / 2.0) * dpi));
    }

    (double W, double H) PillHalfSize()
    {
        double dpi = Math.Max(0.5, _window.CurrentDpi());
        double w = _window.PillHost.ActualWidth * dpi;
        double h = _window.PillHost.ActualHeight * dpi;
        return w < 1 || h < 1 ? (0, 0) : (w / 2.0, h / 2.0);
    }

    static PixelRect? WorkAreaAt(int cx, int cy)
    {
        var monitors = MonitorEnumerator.Enumerate();
        var monitor = monitors.FirstOrDefault(item => item.X <= cx && cx < item.X + item.Width && item.Y <= cy && cy < item.Y + item.Height)
            ?? monitors.FirstOrDefault(item => item.IsPrimary)
            ?? monitors.FirstOrDefault();
        if (monitor == null)
            return null;
        var monitorRect = new PixelRect(monitor.X, monitor.Y, monitor.Width, monitor.Height);
        var reported = new PixelRect(monitor.WorkX, monitor.WorkY, monitor.WorkWidth, monitor.WorkHeight);
        return WorkAreaMath.ExcludeBars(monitorRect, reported, TaskbarBounds.Query());
    }

    bool BeginThrow(double vx, double vy)
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect))
            return false;
        var center = IslandCenter(rect);
        var work = WorkAreaAt(center.X, center.Y);
        if (work == null)
            return false;
        var (halfW, halfH) = PillHalfSize();
        if (halfW <= 0 || halfH <= 0)
            return false;

        _throwWork = work.Value;
        _throwHalfW = halfW;
        _throwHalfH = halfH;
        _throwOffsetX = center.X - rect.Left;
        _throwOffsetY = center.Y - rect.Top;
        _throwBody = new ThrowMath.Body(
            ClampAxis(center.X, _throwWork.X + halfW, _throwWork.Right - halfW),
            ClampAxis(center.Y, _throwWork.Y + halfH, _throwWork.Bottom - halfH),
            vx,
            vy);
        _throwActive = true;
        _window.SyncLoops();
        return true;
    }

    static double ClampAxis(double value, double min, double max) =>
        max < min ? (min + max) / 2.0 : Math.Clamp(value, min, max);

    void StepThrow(double dt)
    {
        _throwBody = ThrowMath.Step(_throwBody, dt, _throwWork, _throwHalfW, _throwHalfH);

        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd != IntPtr.Zero)
        {
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST,
                (int)Math.Round(_throwBody.X - _throwOffsetX),
                (int)Math.Round(_throwBody.Y - _throwOffsetY),
                0, 0, NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        }

        if (!ThrowMath.Settled(_throwBody))
            return;

        int cx = (int)Math.Round(_throwBody.X);
        int cy = (int)Math.Round(_throwBody.Y);
        StopThrow();
        SnapAt(cx, cy);
    }

    void StopThrow()
    {
        _throwActive = false;
        _gliding = false;
        _window.SyncLoops();
    }

    void BeginGlide(int fromX, int fromY, int toX, int toY)
    {
        _gliding = true;
        _glideFromX = fromX;
        _glideFromY = fromY;
        _glideToX = toX;
        _glideToY = toY;
        _glideElapsed = 0;
        _window.SyncLoops();
    }

    void StepGlide(double dt)
    {
        _glideElapsed += dt;

        const double duration = 0.26;
        double t = Math.Clamp(_glideElapsed / duration, 0, 1);
        double eased = 1 - Math.Pow(1 - t, 3);

        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd != IntPtr.Zero)
        {
            int x = (int)Math.Round(_glideFromX + (_glideToX - _glideFromX) * eased);
            int y = (int)Math.Round(_glideFromY + (_glideToY - _glideFromY) * eased);
            NativeMethods.SetWindowPos(hwnd, NativeMethods.HWND_TOPMOST, x, y, 0, 0,
                NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE);
        }

        if (t < 1)
            return;

        _gliding = false;
        _window.SyncLoops();
    }
}
