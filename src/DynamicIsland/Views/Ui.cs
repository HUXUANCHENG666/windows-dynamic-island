using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace DynamicIsland.Views;

sealed class HoverFill
{
    public Brush Normal { get; set; } = Brushes.Transparent;
    public Brush Hover { get; set; } = Brushes.Transparent;
    public Brush? Pressed { get; set; }
}

static class Ui
{
    static readonly CubicEase PressEase = new() { EasingMode = EasingMode.EaseOut };

    public static void Hover(Border border, Brush normal, Brush hover)
    {
        var fill = new HoverFill { Normal = normal, Hover = hover };
        Hover(border, fill);
    }

    public static void Hover(Border border, HoverFill fill)
    {
        Paint(border, fill);
        border.Focusable = false;
        border.Cursor = Cursors.Hand;
        var scale = EnsureScaleTransform(border);
        border.MouseEnter += (_, _) => Paint(border, fill);
        border.MouseLeave += (_, _) =>
        {
            Paint(border, fill);
            AnimateScale(scale, 1.0, 140);
        };
        border.PreviewMouseLeftButtonDown += (_, _) =>
        {
            Paint(border, fill);
            AnimateScale(scale, 0.94, 70);
        };
        border.PreviewMouseLeftButtonUp += (_, _) =>
        {
            Paint(border, fill);
            AnimateScale(scale, 1.0, 160);
        };
        border.LostMouseCapture += (_, _) =>
        {
            Paint(border, fill);
            AnimateScale(scale, 1.0, 140);
        };
        border.PreviewTouchDown += (_, _) => AnimateScale(scale, 0.94, 65);
        border.PreviewTouchUp += (_, _) => AnimateScale(scale, 1.0, 160);
        border.TouchLeave += (_, _) => AnimateScale(scale, 1.0, 140);
    }

    public static void Paint(Border border, HoverFill fill)
    {
        bool over = border.IsMouseOver;
        bool pressed = over && Mouse.LeftButton == MouseButtonState.Pressed;
        border.Background = pressed && fill.Pressed != null ? fill.Pressed
            : over ? fill.Hover
            : fill.Normal;
    }

    public static void Text(TextBlock block, string value)
    {
        if (!string.Equals(block.Text, value, StringComparison.Ordinal))
            block.Text = value;
    }

    static ScaleTransform EnsureScaleTransform(FrameworkElement element)
    {
        element.RenderTransformOrigin = new Point(0.5, 0.5);
        if (element.RenderTransform is ScaleTransform existing)
            return existing;
        var scale = new ScaleTransform(1.0, 1.0);
        element.RenderTransform = scale;
        return scale;
    }

    static void AnimateScale(ScaleTransform scale, double target, int ms)
    {
        var duration = new Duration(TimeSpan.FromMilliseconds(ms));
        var animX = new DoubleAnimation(target, duration) { EasingFunction = PressEase };
        var animY = new DoubleAnimation(target, duration) { EasingFunction = PressEase };
        scale.BeginAnimation(ScaleTransform.ScaleXProperty, animX);
        scale.BeginAnimation(ScaleTransform.ScaleYProperty, animY);
    }
}
