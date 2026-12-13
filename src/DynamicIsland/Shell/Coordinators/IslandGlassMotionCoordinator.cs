using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Threading;
using DynamicIsland.Core.Geometry;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Media;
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
    readonly ScaleTransform _pillScale = new(1, 1);
    readonly TranslateTransform _pillMagnet = new(0, 0);
    readonly TransformGroup _pillTransform = new();
    readonly DropShadowEffect _pillShadow;
    readonly BitmapCache _pillCache;

    readonly RadialGradientBrush _ambientBrush;
    readonly GradientStop _ambientCenterStop;
    readonly GradientStop _ambientEdgeStop;
    readonly LinearGradientBrush _edgeGlowBrush;
    readonly GradientStop _edgeStop0;
    readonly GradientStop _edgeStop1;
    readonly GradientStop _edgeStop2;
    readonly SolidColorBrush _accentBrush = new(Color.FromRgb(0x74, 0xC6, 0xFF));

    RgbColor _currentAccent = AccentColorMath.DefaultAccent;
    double _glowPhase;
    double _ambientOpacity;
    bool _edgeGlowActive;
    bool _magnetActive;

    GlassGeometry _glassGeometry;
    DateTime _lastCaptureUtc;
    bool _liquidWasMoving;
    double _glassPillW;
    double _glassPillH;
    bool _motionEffectsOff;

    public bool IsMotionEffectsOff => _motionEffectsOff;
    public bool IsBounceSettled => _bounce.IsSettled;
    public bool IsGlassActive =>
        AppearancePolicy.IsTranslucent(AppearancePolicy.ParseSkin(_settings.IslandSkin))
        && _window.GlassHost.Visibility == Visibility.Visible;
    public bool IsGlassRippleActive =>
        AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Glass
        && _window.GlassHost.Visibility == Visibility.Visible
        && !(_liquid.IsSettled && _optics.IsSettled);
    public bool IsGlowAnimating => _edgeGlowActive || _magnetActive;
    public bool EffectiveLowPower =>
        AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Acrylic
        || _refraction.EffectiveLowPower;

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

        _pillTransform.Children.Add(_pillScale);
        _pillTransform.Children.Add(_pillMagnet);

        _ambientCenterStop = new GradientStop(Color.FromArgb(0x52, 0x74, 0xC6, 0xFF), 0);
        _ambientEdgeStop = new GradientStop(Color.FromArgb(0x00, 0x74, 0xC6, 0xFF), 1);
        _ambientBrush = new RadialGradientBrush
        {
            GradientOrigin = new Point(0.22, 0.25),
            Center = new Point(0.28, 0.35),
            RadiusX = 0.78,
            RadiusY = 0.92
        };
        _ambientBrush.GradientStops.Add(_ambientCenterStop);
        _ambientBrush.GradientStops.Add(_ambientEdgeStop);

        _edgeStop0 = new GradientStop(Color.FromArgb(0x28, 0x63, 0xD2, 0xFF), 0);
        _edgeStop1 = new GradientStop(Color.FromArgb(0xEE, 0x63, 0xD2, 0xFF), 0.5);
        _edgeStop2 = new GradientStop(Color.FromArgb(0x28, 0x63, 0xD2, 0xFF), 1);
        _edgeGlowBrush = new LinearGradientBrush
        {
            StartPoint = new Point(0, 0),
            EndPoint = new Point(1, 1)
        };
        _edgeGlowBrush.GradientStops.Add(_edgeStop0);
        _edgeGlowBrush.GradientStops.Add(_edgeStop1);
        _edgeGlowBrush.GradientStops.Add(_edgeStop2);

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
        _window.PillHost.RenderTransform = _pillTransform;
        _window.Pill.Fill = Theme.IslandFill;
        _window.Pill.Effect = _pillShadow;
        _window.PillStroke.Stroke = Theme.Hairline;
        _window.PillStroke.StrokeThickness = 1.6;
        _window.AmbientGlow.Fill = _ambientBrush;
        _window.EdgeGlowStroke.Stroke = _edgeGlowBrush;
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
        _window.ExpandedIdle.ApplySkin(skin);
        _window.QuickMenuCard.ApplySkin(skin);
        if (!AppearancePolicy.IsTranslucent(skin))
        {
            _window.Pill.Effect = _pillShadow;
            _liquid.Reset();
            _optics.Reset();
            _liquidWasMoving = false;
            _refraction.Clear();
            GlassSkin.UpdateRefraction(_window, null, null);
        }
        else if (skin == IslandSkin.Acrylic)
        {
            _liquid.Reset();
            _optics.Reset();
            _liquidWasMoving = false;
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
        double vx = visualX - _pillMagnet.X;
        double vy = visualY - _pillMagnet.Y;
        return (ox + (vx - ox) / sx, oy + (vy - oy) / sy);
    }

    /// <summary>
    /// 紧凑态微距磁吸 + 专辑封面氛围光晕 + 动态边缘呼吸流光。
    /// 全部使用预分配笔刷属性更新，零 GC 分配、核显开销极低。
    /// </summary>
    public void StepExpressiveVisuals(double dt, bool mediaActive, RgbColor targetAccent, EdgeGlowKind glowKind, bool moving)
    {
        dt = Math.Clamp(dt, 0.001, 0.1);
        _glowPhase += dt;

        // 1. 紧凑态微距磁吸：仅鼠标靠近胶囊时轻微朝光标偏移（±3 DIP）；触屏不偏移防止追着手指跑。
        double targetMx = 0, targetMy = 0;
        if (!moving && _window.LastPointerKind != PointerKind.Touch && !_director.Expanded && !_director.ShowAsDot && _director.PointerInside
            && NativeMethods.GetCursorPos(out var cursor))
        {
            try
            {
                var local = _window.PointFromScreen(new Point(cursor.X, cursor.Y));
                double left = System.Windows.Controls.Canvas.GetLeft(_window.PillHost);
                double top = System.Windows.Controls.Canvas.GetTop(_window.PillHost);
                if (double.IsNaN(left)) left = 0;
                if (double.IsNaN(top)) top = 0;
                double cx = left + _window.PillHost.ActualWidth * 0.5;
                double cy = top + _window.PillHost.ActualHeight * 0.5;
                double halfW = Math.Max(20, _window.PillHost.ActualWidth * 0.5);
                double halfH = Math.Max(16, _window.PillHost.ActualHeight * 0.5);
                targetMx = Math.Clamp((local.X - cx) / halfW, -1, 1) * 3.0;
                targetMy = Math.Clamp((local.Y - cy) / halfH, -1, 1) * 2.0;
            }
            catch { }
        }
        double magnetLerp = 1 - Math.Exp(-14 * dt);
        _pillMagnet.X += (targetMx - _pillMagnet.X) * magnetLerp;
        _pillMagnet.Y += (targetMy - _pillMagnet.Y) * magnetLerp;
        if (Math.Abs(_pillMagnet.X) < 0.03 && Math.Abs(targetMx) < 0.01) _pillMagnet.X = 0;
        if (Math.Abs(_pillMagnet.Y) < 0.03 && Math.Abs(targetMy) < 0.01) _pillMagnet.Y = 0;
        _magnetActive = Math.Abs(_pillMagnet.X) > 0.03 || Math.Abs(_pillMagnet.Y) > 0.03;

        // 2. 专辑封面动态取色平滑过渡 + 氛围光晕
        var goalColor = mediaActive ? targetAccent : AccentColorMath.DefaultAccent;
        double colorStep = 1 - Math.Exp(-6.5 * dt);
        _currentAccent = AccentColorMath.Lerp(_currentAccent, goalColor, colorStep);
        var wpfAccent = Color.FromRgb(_currentAccent.R, _currentAccent.G, _currentAccent.B);
        if (_accentBrush.Color != wpfAccent)
            _accentBrush.Color = wpfAccent;
        _window.CompactMedia.SetAccent(_accentBrush);
        _window.ExpandedMedia.SetAccent(_accentBrush);

        double targetAmbient = _settings.ShowAmbientGlow && mediaActive && !_director.ShowAsDot
            && _director.Mode == IslandMode.Media
            ? (_director.Expanded ? 0.52 : 0.34)
            : 0;
        _ambientOpacity += (targetAmbient - _ambientOpacity) * (1 - Math.Exp(-7 * dt));
        if (_ambientOpacity < 0.005)
        {
            _ambientOpacity = 0;
            _window.AmbientGlow.Opacity = 0;
        }
        else
        {
            _ambientCenterStop.Color = Color.FromArgb(0x66, _currentAccent.R, _currentAccent.G, _currentAccent.B);
            _ambientEdgeStop.Color = Color.FromArgb(0x00, _currentAccent.R, _currentAccent.G, _currentAccent.B);
            _window.AmbientGlow.Opacity = _ambientOpacity;
        }

        // 3. 动态边缘流光与状态呼吸
        bool showEdge = _settings.ShowEdgeGlow && !_director.ShowAsDot && glowKind != EdgeGlowKind.None;
        if (!showEdge)
        {
            _edgeGlowActive = false;
            if (_window.EdgeGlowStroke.Opacity > 0)
                _window.EdgeGlowStroke.Opacity = 0;
            return;
        }

        var sample = GlowPolicy.Sample(glowKind, _glowPhase, _currentAccent);
        double rad = sample.SweepAngle * Math.PI / 180.0;
        double dx = Math.Cos(rad) * 0.5;
        double dy = Math.Sin(rad) * 0.5;
        _edgeGlowBrush.StartPoint = new Point(0.5 - dx, 0.5 - dy);
        _edgeGlowBrush.EndPoint = new Point(0.5 + dx, 0.5 + dy);
        _edgeStop0.Color = Color.FromArgb(0x18, sample.Color.R, sample.Color.G, sample.Color.B);
        _edgeStop1.Color = Color.FromArgb(0xEE, sample.Color.R, sample.Color.G, sample.Color.B);
        _edgeStop2.Color = Color.FromArgb(0x18, sample.Color.R, sample.Color.G, sample.Color.B);
        _window.EdgeGlowStroke.Opacity = sample.Opacity;
        _edgeGlowActive = true;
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

        bool translucent = IsGlassActive;
        bool isLiquidGlass = AppearancePolicy.ParseSkin(_settings.IslandSkin) == IslandSkin.Glass;
        bool released = !moving && _liquidWasMoving;
        _liquidWasMoving = moving;
        if (translucent)
        {
            if (isLiquidGlass)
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
            }
            bool resizing = !_animator.IsSettled;
            PresentGlass(dt, left, top, pillW, pillH, originX, originY, moving, resizing, isAcrylic: !isLiquidGlass);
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
        bool translucent = !_window.IsShuttingDown && AppearancePolicy.IsTranslucent(AppearancePolicy.ParseSkin(_settings.IslandSkin));
        bool enabled = GlassCaptureAffinity.TrySet(hwnd, translucent);
        _refraction.AllowLiveInterior = enabled;
    }

    public ValueTask DisposeAsync() => _refraction.DisposeAsync();

    void PresentGlass(double dt, double left, double top, double pillW, double pillH, double originX, double originY, bool moving, bool resizing, bool isAcrylic)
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

        if (!isAcrylic)
            _optics.Step(dt, visualLeft, visualTop, visualW, visualH, dpi);
        var optics = isAcrylic ? default : _optics.Frame(visualW / (double)pillWidth, visualH / (double)pillHeight);
        double age = _lastCaptureUtc == default ? double.MaxValue : (DateTime.UtcNow - _lastCaptureUtc).TotalSeconds;
        bool frostedCapture = isAcrylic || _director.LiveTranslateOpen || _director.QuickMenuOpen;

        if (GlassWork.ShouldCapture(moving, resizing, age, _refraction.CaptureInFlight, frostedCapture, isAcrylic || _refraction.EffectiveLowPower) &&
            _refraction.TryBeginCapture(pillLeft, pillTop, pillWidth, pillHeight, visualLeft, visualTop, visualW, visualH, radius * dpi, dpi))
            _lastCaptureUtc = DateTime.UtcNow;

        double frostSpread = isAcrylic ? 5.5 : (_director.LiveTranslateOpen ? 3.5 : (_director.QuickMenuOpen ? 2.6 : 1.0));
        if (_refraction.TryPresent(pillWidth, pillHeight, radius * dpi, isAcrylic ? null : _liquid, moving || resizing, dpi, visualLeft, visualTop, visualW / (double)pillWidth, visualH / (double)pillHeight, optics, frostSpread))
            GlassSkin.UpdateRefraction(_window, _refraction.Image, _refraction.Shade, _refraction.GpuImage);
        GlassSkin.UpdateAdaptiveScrim(_window, _refraction.BackdropLuma, frostedCapture);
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
