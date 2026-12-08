using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Threading;
using DynamicIsland.Core.Geometry;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Motion;
using DynamicIsland.Core.Settings;
using DynamicIsland.Native;
using DynamicIsland.Visuals;

namespace DynamicIsland.Shell.Coordinators;

/// <summary>
/// 管理液态玻璃与 Q 弹形变、折射捕获与帧呈现、移动期间特效降级以及窗口捕获排除标志。
/// </summary>
internal sealed class IslandGlassMotionCoordinator : IAsyncDisposable
{
    readonly IslandWindow _window;
    readonly AppSettings _settings;
    readonly IslandDirector _director;
    readonly IslandAnimator _animator;
    readonly IslandDragThrowCoordinator _drag;

    readonly LiquidBounce _bounce = new();
    readonly LiquidSurface _liquid = new();
    readonly LiquidOptics _optics = new();
    readonly GlassRefractionBuffer _refraction = new();
    readonly AcrylicBackdropHost _acrylic = new();
    readonly ScaleTransform _pillScale = new(1, 1);
    readonly DropShadowEffect _pillShadow;
    readonly BitmapCache _pillCache;

    GlassGeometry _glassGeometry;
    DateTime _lastCaptureUtc;
    bool _liquidWasMoving;
    double _glassPillW;
    double _glassPillH;
    bool _motionEffectsOff;

    public bool IsMotionEffectsOff => _motionEffectsOff;
    public bool IsBounceSettled => _bounce.IsSettled;
    public bool IsGlassActive =>
        AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Glass
        && _window.GlassHost.Visibility == Visibility.Visible;
    public bool IsGlassRippleActive => IsGlassActive && !(_liquid.IsSettled && _optics.IsSettled);
    public bool EffectiveLowPower => _refraction.EffectiveLowPower;

    public void ApplyPerformanceProfile(PerformanceProfile profile)
    {
        _refraction.PerformanceProfile = profile;
    }

    public IslandGlassMotionCoordinator(
        IslandWindow window,
        AppSettings settings,
        IslandDirector director,
        IslandAnimator animator,
        IslandDragThrowCoordinator drag)
    {
        _window = window;
        _settings = settings;
        _director = director;
        _animator = animator;
        _drag = drag;

        _pillShadow = new DropShadowEffect
        {
            Color = Colors.Black,
            BlurRadius = 18,
            ShadowDepth = 7,
            Direction = 270,
            Opacity = 0.48,
            RenderingBias = RenderingBias.Performance
        };
        _pillCache = new BitmapCache { EnableClearType = false, SnapsToDevicePixels = false };

        _refraction.FrameReady = () =>
        {
            if (_window.IsShuttingDown || _window.Dispatcher.HasShutdownStarted)
                return;
            _window.Dispatcher.BeginInvoke(() =>
            {
                if (!_window.IsShuttingDown && _refraction.PresentReady())
                    GlassSkin.UpdateRefraction(_window, _refraction.Image, _refraction.Shade, _refraction.GpuImage);
            }, DispatcherPriority.Render);
        };
    }

    public void InitializeVisuals()
    {
        _window.PillHost.RenderTransform = _pillScale;
        _window.Pill.Fill = Theme.IslandFill;
        _window.Pill.Effect = _pillShadow;
        _window.PillStroke.Stroke = Theme.Hairline;
        _window.PillStroke.StrokeThickness = 1.6;
        _window.ContentHost.Background = Brushes.Transparent;
        _refraction.PerformanceProfile = AppearancePolicy.ParsePerformance(_settings.PerformanceMode);
        ApplySkin(AppearancePolicy.ParseSkin(_settings.IslandSkin));
    }

    public void ApplySkin(IslandSkin skin)
    {
        GlassSkin.Apply(_window, skin);
        _window.ExpandedMedia.ApplySkin(skin);
        _window.ExpandedTimer.ApplySkin(skin);
        _window.TranslateNotice.ApplySkin(skin);
        if (skin != IslandSkin.Acrylic)
            _acrylic.Hide();
        if (skin != IslandSkin.Glass)
        {
            _window.Pill.Effect = skin == IslandSkin.Default ? _pillShadow : null;
            _liquid.Reset();
            _optics.Reset();
            _liquidWasMoving = false;
            _refraction.Clear();
            GlassSkin.UpdateRefraction(_window, null, null);
        }
        SyncCaptureAffinity();
    }

    public void DecorateGlass(Geometry geometry, double width, double height, double radius)
    {
        _glassGeometry = new GlassGeometry(width, height, radius > 0 ? radius : Math.Min(width, height) * 0.5);
        bool motion = AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Glass
            && _director.Expanded
            && !_director.ShowAsDot
            && _animator.IsSettled
            && !_drag.IsMoving;
        GlassSkin.Decorate(_window, geometry, width, height, motion);
    }

    public (double X, double Y) UnscalePillPoint(double visualX, double visualY)
    {
        double width = Math.Max(1, _window.PillHost.ActualWidth);
        double height = Math.Max(1, _window.PillHost.ActualHeight);
        double ox = _window.PillHost.RenderTransformOrigin.X * width;
        double oy = _window.PillHost.RenderTransformOrigin.Y * height;
        double sx = Math.Max(0.05, _pillScale.ScaleX);
        double sy = Math.Max(0.05, _pillScale.ScaleY);
        return (ox + (visualX - ox) / sx, oy + (visualY - oy) / sy);
    }

    public void ApplyMotionEffects(bool moving)
    {
        if (moving == _motionEffectsOff)
            return;
        _motionEffectsOff = moving;
        if (moving)
        {
            _window.Pill.Effect = null;
            bool translucent = AppearancePolicy.IsTranslucent(AppearancePolicy.ParseSkin(_settings.IslandSkin));
            _window.Pill.CacheMode = translucent ? null : _pillCache;
        }
        else
        {
            ApplySkin(AppearancePolicy.ParseSkin(_settings.IslandSkin));
            _window.Pill.CacheMode = null;
        }
    }

    public void StepLiquidMotion(double dt, bool moving)
    {
        var (vx, vy) = _drag.LiquidVelocity();
        var anchor = _drag.Anchor;
        var (originX, originY) = LiquidDrag.TransformOrigin(
            DockedTop(anchor), DockedBottom(anchor), DockedLeft(anchor), DockedRight(anchor));
        _window.PillHost.RenderTransformOrigin = new Point(originX, originY);

        double left = System.Windows.Controls.Canvas.GetLeft(_window.PillHost);
        double top = System.Windows.Controls.Canvas.GetTop(_window.PillHost);
        if (double.IsNaN(left)) left = 0;
        if (double.IsNaN(top)) top = 0;

        double pillW = Math.Max(1, _window.PillHost.ActualWidth);
        double pillH = Math.Max(1, _window.PillHost.ActualHeight);
        double roomLeft = left;
        double roomRight = Math.Max(0, _window.ActualWidth - left - pillW);
        double roomTop = top;
        double roomBottom = Math.Max(0, _window.ActualHeight - top - pillH);
        double roomX = originX <= 0.01 ? roomRight : originX >= 0.99 ? Math.Max(0, roomLeft) : 2 * Math.Min(Math.Max(0, roomLeft), roomRight);
        double roomY = originY <= 0.01 ? roomBottom : originY >= 0.99 ? Math.Max(0, roomTop) : 2 * Math.Min(Math.Max(0, roomTop), roomBottom);
        var (maxX, maxY) = LiquidDrag.MaxFit(pillW, pillH, roomX, roomY);

        _bounce.Step(dt, moving, vx, vy, maxX, maxY);
        _pillScale.ScaleX = _bounce.ScaleX;
        _pillScale.ScaleY = _bounce.ScaleY;

        bool glass = IsGlassActive;
        bool acrylic = AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Acrylic;
        bool released = !moving && _liquidWasMoving;
        _liquidWasMoving = moving;
        if (acrylic)
        {
            UpdateAcrylicBackdrop(left, top, pillW, pillH, originX, originY);
        }
        else
        {
            _acrylic.Hide();
        }
        if (glass)
        {
            _liquid.EnsureSize(pillW, pillH);
            double stretch = Math.Abs(_bounce.ScaleX - 1) + Math.Abs(_bounce.ScaleY - 1);
            double sizePulse = Math.Abs(pillW - _glassPillW) + Math.Abs(pillH - _glassPillH);
            if (_glassPillW > 0 && sizePulse > 1)
                _liquid.InjectForce(0.5, 0.5, (float)Math.Min(0.28, sizePulse * 0.004), 0.42f);
            _glassPillW = pillW;
            _glassPillH = pillH;
            _liquid.Step(dt, vx, vy, moving, released, stretch);
            GlassSkin.ApplySurface(_window, _liquid, pillW, pillH, vx, vy, moving);

            bool resizing = !_animator.IsSettled;
            PresentGlass(dt, left, top, pillW, pillH, originX, originY, moving, resizing);
        }
        else
        {
            if (!moving)
            {
                _liquid.Reset();
                _optics.Reset();
            }
            if (_window.GlassRefraction.Source != null || _window.GlassShade.Source != null || _window.GlassGpu.Source != null)
            {
                _refraction.Clear();
                GlassSkin.UpdateRefraction(_window, null, null);
            }
        }
    }

    public void SyncCaptureAffinity()
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero)
        {
            _refraction.AllowLiveInterior = false;
            return;
        }
        bool glass = !_window.IsShuttingDown && AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Glass;
        bool enabled = GlassCaptureAffinity.TrySet(hwnd, glass);
        _refraction.AllowLiveInterior = enabled;
    }

    public ValueTask DisposeAsync()
    {
        _acrylic.Dispose();
        return _refraction.DisposeAsync();
    }

    void UpdateAcrylicBackdrop(double left, double top, double pillW, double pillH, double originX, double originY)
    {
        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero || _window.IsShuttingDown || _window.Opacity < 0.05 || !NativeMethods.GetWindowRect(hwnd, out var rect))
        {
            _acrylic.Hide();
            return;
        }

        double dpi = Math.Max(0.5, _window.CurrentDpi());
        double radius = _glassGeometry.SafeRadius > 0 ? _glassGeometry.SafeRadius : Math.Min(pillW, pillH) * 0.5;
        double scaleX = _pillScale.ScaleX;
        double scaleY = _pillScale.ScaleY;
        int pillLeft = rect.Left + (int)Math.Round(left * dpi);
        int pillTop = rect.Top + (int)Math.Round(top * dpi);
        int visualW = Math.Max(1, (int)Math.Round(pillW * scaleX * dpi));
        int visualH = Math.Max(1, (int)Math.Round(pillH * scaleY * dpi));
        int visualLeft = pillLeft + (int)Math.Round(originX * pillW * (1 - scaleX) * dpi);
        int visualTop = pillTop + (int)Math.Round(originY * pillH * (1 - scaleY) * dpi);
        double scaledRadius = radius * Math.Min(scaleX, scaleY) * dpi;
        _acrylic.Update(hwnd, visualLeft, visualTop, visualW, visualH, scaledRadius, show: !_director.ShowAsDot && pillW >= 16 && pillH >= 16);
    }

    void PresentGlass(double dt, double left, double top, double pillW, double pillH, double originX, double originY, bool moving, bool resizing)
    {
        if (!GlassWork.ShouldRefreshVisuals(moving, resizing))
            return;

        var hwnd = new WindowInteropHelper(_window).Handle;
        if (hwnd == IntPtr.Zero || !NativeMethods.GetWindowRect(hwnd, out var rect) || pillW < 8 || pillH < 8)
        {
            GlassSkin.UpdateRefraction(_window, null, null);
            return;
        }

        double radius = _glassGeometry.SafeRadius > 0 ? _glassGeometry.SafeRadius : Math.Min(pillW, pillH) * 0.5;
        double dpi = Math.Max(0.5, _window.CurrentDpi());
        int pillLeft = rect.Left + (int)Math.Round(left * dpi);
        int pillTop = rect.Top + (int)Math.Round(top * dpi);
        int pillWidth = Math.Max(1, (int)Math.Round(pillW * dpi));
        int pillHeight = Math.Max(1, (int)Math.Round(pillH * dpi));
        double scaleX = _pillScale.ScaleX;
        double scaleY = _pillScale.ScaleY;
        int visualW = Math.Max(1, (int)Math.Round(pillW * scaleX * dpi));
        int visualH = Math.Max(1, (int)Math.Round(pillH * scaleY * dpi));
        int visualLeft = pillLeft + (int)Math.Round(originX * pillW * (1 - scaleX) * dpi);
        int visualTop = pillTop + (int)Math.Round(originY * pillH * (1 - scaleY) * dpi);

        _optics.Step(dt, visualLeft, visualTop, visualW, visualH, dpi);
        var optics = _optics.Frame(visualW / (double)pillWidth, visualH / (double)pillHeight);
        double age = _lastCaptureUtc == default ? double.MaxValue : (DateTime.UtcNow - _lastCaptureUtc).TotalSeconds;

        if (GlassWork.ShouldCapture(moving, resizing, age, _refraction.CaptureInFlight, _director.LiveTranslateOpen, _refraction.EffectiveLowPower) &&
            _refraction.TryBeginCapture(pillLeft, pillTop, pillWidth, pillHeight, visualLeft, visualTop, visualW, visualH, radius * dpi, dpi))
            _lastCaptureUtc = DateTime.UtcNow;

        if (_refraction.TryPresent(pillWidth, pillHeight, radius * dpi, _liquid, moving || resizing, dpi, visualLeft, visualTop, visualW / (double)pillWidth, visualH / (double)pillHeight, optics, _director.LiveTranslateOpen ? 3.5 : 1))
            GlassSkin.UpdateRefraction(_window, _refraction.Image, _refraction.Shade, _refraction.GpuImage);
        GlassSkin.UpdateAdaptiveScrim(_window, _refraction.BackdropLuma, _director.LiveTranslateOpen);
    }

    static bool DockedTop(DockAnchor anchor) =>
        anchor is DockAnchor.TopLeft or DockAnchor.TopCenter or DockAnchor.TopRight;

    static bool DockedBottom(DockAnchor anchor) =>
        anchor is DockAnchor.BottomLeft or DockAnchor.BottomCenter or DockAnchor.BottomRight;

    static bool DockedLeft(DockAnchor anchor) =>
        anchor is DockAnchor.TopLeft or DockAnchor.LeftCenter or DockAnchor.BottomLeft;

    static bool DockedRight(DockAnchor anchor) =>
        anchor is DockAnchor.TopRight or DockAnchor.RightCenter or DockAnchor.BottomRight;
}
