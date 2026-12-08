using System.Windows;
using System.Windows.Media;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Motion;
using DynamicIsland.Shell;

namespace DynamicIsland.Visuals;

/// <summary>
/// 液态玻璃只画在岛的圆角轮廓上：折射层 + 自适应柔和暗纱（浅色网页/实时翻译自动压暗保可读性，深色背景保持通透）。
/// 已清理历史残留的 4 个隐藏光斑节点，减少视觉树与每帧变换开销。
/// </summary>
static class GlassSkin
{
    static readonly Brush Body = MakeBody();
    static readonly Brush AcrylicSheen = MakeAcrylicSheen();
    static readonly Brush Rim = MakeRim();
    static readonly Brush AdaptiveScrimBrush = MakeAdaptiveScrim();

    public static void Apply(IslandWindow window, IslandSkin skin)
    {
        if (skin == IslandSkin.Glass)
        {
            window.Pill.Fill = Body;
            window.Pill.Effect = null;
            window.Pill.CacheMode = null;
            window.PillStroke.Stroke = Rim;
            window.PillStroke.StrokeThickness = 1.5;
            window.GlassHost.Visibility = Visibility.Visible;
            window.GlassScrim.Fill = AdaptiveScrimBrush;
            window.GlassScrim.Opacity = 0.14;
            window.GlassThickness.Fill = Brushes.Transparent;
            window.GlassSpecular.Fill = Brushes.Transparent;
            window.GlassLip.Fill = Brushes.Transparent;
            window.ContentHost.Effect = null;
            RenderOptions.SetBitmapScalingMode(window.GlassShade, BitmapScalingMode.Fant);
            RenderOptions.SetBitmapScalingMode(window.GlassRefraction, BitmapScalingMode.Fant);
            RenderOptions.SetBitmapScalingMode(window.GlassGpu, BitmapScalingMode.Fant);
        }
        else if (skin == IslandSkin.Acrylic)
        {
            // 磨砂毛玻璃（单窗口 GPU 零回读 320px 奶油磨砂）：零闪烁、精确圆角裁剪、极低核显开销。
            window.Pill.Fill = AcrylicSheen;
            window.Pill.Effect = null;
            window.Pill.CacheMode = null;
            window.PillStroke.Stroke = Rim;
            window.PillStroke.StrokeThickness = 1.35;
            window.GlassHost.Visibility = Visibility.Visible;
            window.GlassScrim.Fill = AdaptiveScrimBrush;
            window.GlassScrim.Opacity = 0.24;
            window.GlassThickness.Fill = Brushes.Transparent;
            window.GlassSpecular.Fill = Brushes.Transparent;
            window.GlassLip.Fill = Brushes.Transparent;
            window.ContentHost.Effect = null;
            RenderOptions.SetBitmapScalingMode(window.GlassShade, BitmapScalingMode.Fant);
            RenderOptions.SetBitmapScalingMode(window.GlassRefraction, BitmapScalingMode.Fant);
            RenderOptions.SetBitmapScalingMode(window.GlassGpu, BitmapScalingMode.Fant);
        }
        else
        {
            window.GlassHost.Visibility = Visibility.Collapsed;
            window.GlassScrim.Opacity = 0;
            UpdateRefraction(window, null, null);
            window.Pill.Fill = Theme.IslandFill;
            window.PillStroke.Stroke = Theme.Hairline;
            window.PillStroke.StrokeThickness = 1.6;
            window.ContentHost.Effect = null;
        }
    }

    public static void Decorate(IslandWindow window, Geometry geometry, double width, double height, bool animate)
    {
        window.GlassHost.Clip = geometry;
        window.GlassScrim.Data = geometry;
        window.GlassThickness.Data = geometry;
        window.GlassSpecular.Data = geometry;
        window.GlassLip.Data = geometry;
    }

    public static void ApplySurface(IslandWindow window, LiquidSurface surface, double width, double height, double vx, double vy, bool moving)
    {
        // 液态玻璃的高光与折射由 GPU/CPU 渲染器直接输出，无需再驱动死节点。
    }

    /// <summary>
    /// 按采样背景平均亮度（0~1）与是否处于实时翻译模式，平滑调整胶囊内柔和暗纱透明度：
    /// 深色壁纸保持通透清水玻璃；纯白网页或字幕阅读时自动柔和压暗，保证白字清晰且无矩形内框。
    /// </summary>
    public static void UpdateAdaptiveScrim(IslandWindow window, double backdropLuma, bool frostedSubtitle)
    {
        if (window.GlassHost.Visibility != Visibility.Visible)
            return;
        double luma = Math.Clamp(backdropLuma, 0, 1);
        double brightBoost = Math.Clamp((luma - 0.34) / 0.56, 0, 1);
        double target = frostedSubtitle
            ? 0.36 + 0.20 * brightBoost
            : 0.08 + 0.36 * brightBoost;
        double current = window.GlassScrim.Opacity;
        // 指数平滑过渡，避免滚动网页时背景明暗突变导致闪烁
        double next = Math.Abs(target - current) < 0.01 ? target : current + (target - current) * 0.18;
        window.GlassScrim.Opacity = next;
    }

    public static void UpdateRefraction(IslandWindow window, ImageSource? image, ImageSource? shade, ImageSource? gpu = null)
    {
        bool useGpu = gpu != null;
        window.GlassGpu.Source = gpu;
        window.GlassGpu.Visibility = useGpu ? Visibility.Visible : Visibility.Collapsed;
        window.GlassRefraction.Source = useGpu ? null : image;
        window.GlassRefraction.Visibility = !useGpu && image != null ? Visibility.Visible : Visibility.Collapsed;
        window.GlassShade.Source = useGpu ? null : shade;
        window.GlassShade.Visibility = !useGpu && shade != null ? Visibility.Visible : Visibility.Collapsed;
    }

    static Brush MakeBody()
    {
        var brush = new LinearGradientBrush
        {
            StartPoint = new Point(0.28, 0),
            EndPoint = new Point(0.55, 1)
        };
        brush.GradientStops.Add(Stop(0x18, 0xF4, 0xFB, 0xFF, 0));
        brush.GradientStops.Add(Stop(0x0C, 0xD0, 0xE8, 0xF4, 0.20));
        brush.GradientStops.Add(Stop(0x06, 0xA8, 0xC8, 0xDC, 0.50));
        brush.GradientStops.Add(Stop(0x0E, 0x78, 0x9C, 0xB4, 0.82));
        brush.GradientStops.Add(Stop(0x16, 0x5A, 0x80, 0x9A, 1));
        brush.Freeze();
        return brush;
    }

    static Brush MakeAcrylicSheen()
    {
        var brush = new LinearGradientBrush
        {
            StartPoint = new Point(0.25, 0),
            EndPoint = new Point(0.55, 1)
        };
        // 顶部柔和微亮玻璃光泽，底部几乎完全透明，让底层 DWM Acrylic 清晰透出。
        brush.GradientStops.Add(Stop(0x22, 0xFF, 0xFF, 0xFF, 0));
        brush.GradientStops.Add(Stop(0x0A, 0xE8, 0xF2, 0xFF, 0.28));
        brush.GradientStops.Add(Stop(0x04, 0x00, 0x00, 0x00, 1));
        brush.Freeze();
        return brush;
    }

    static Brush MakeRim()
    {
        var brush = new LinearGradientBrush
        {
            StartPoint = new Point(0.05, 0),
            EndPoint = new Point(0.95, 1)
        };
        brush.GradientStops.Add(Stop(0xB4, 0xF4, 0xFB, 0xFF, 0));
        brush.GradientStops.Add(Stop(0x72, 0xFF, 0xFF, 0xFF, 0.38));
        brush.GradientStops.Add(Stop(0x58, 0xC8, 0xE4, 0xF4, 1));
        brush.Freeze();
        return brush;
    }

    static Brush MakeAdaptiveScrim()
    {
        var brush = new LinearGradientBrush
        {
            StartPoint = new Point(0.5, 0),
            EndPoint = new Point(0.5, 1)
        };
        brush.GradientStops.Add(Stop(0xD8, 0x0B, 0x10, 0x18, 0));
        brush.GradientStops.Add(Stop(0xF0, 0x09, 0x0D, 0x14, 1));
        brush.Freeze();
        return brush;
    }

    static GradientStop Stop(byte a, byte r, byte g, byte b, double offset) =>
        new(Color.FromArgb(a, r, g, b), offset);
}
