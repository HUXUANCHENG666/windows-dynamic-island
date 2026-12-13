using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using DynamicIsland.Core.LiveTranslate;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class LiveTranslateView : UserControl
{
    public event EventHandler? CloseRequested;
    public event EventHandler? CancelRequested;
    public event Action? ResizeStarted;
    public event Action<double, double>? ResizeDelta;
    public event Action? ResizeCompleted;

    const double ScrollLine = 48;

    double? _progress;
    Storyboard? _indeterminate;
    bool _vertical;
    bool _resizing;
    Point _resizeOriginScreen;
    bool _stickToEnd = true;
    bool _programmaticScroll;
    bool _pendingStick;
    int _stickGeneration;
    IReadOnlyList<LiveTranslateCaption>? _items;

    public LiveTranslateView()
    {
        InitializeComponent();
        TitleText.FontFamily = new FontFamily(IslandFonts.Ui);
        Status.FontFamily = TitleText.FontFamily;
        CloseText.FontFamily = TitleText.FontFamily;
        CancelText.FontFamily = TitleText.FontFamily;
        TitleText.Foreground = Theme.Title;
        Status.Foreground = Theme.Artist;
        CloseText.Foreground = Theme.Title;
        CancelText.Foreground = Theme.Title;
        Dot.Fill = Theme.Live;
        ProgressHost.Background = Theme.Track;
        ProgressBar.Background = Theme.Live;
        IndeterminateBar.Background = Theme.Live;
        ProgressHost.SizeChanged += (_, _) => ApplyProgress(restartIndeterminate: true);
        CaptionScroll.Background = Brushes.Transparent;
        CaptionList.SizeChanged += (_, _) =>
        {
            if (_stickToEnd)
                QueueStickToEnd();
        };
        Ui.Hover(CloseTranslate, Theme.Chip, Theme.ChipHover);
        Ui.Hover(CancelDownload, Theme.Chip, Theme.ChipHover);
        CloseTranslate.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            CloseRequested?.Invoke(this, EventArgs.Empty);
        };
        CancelDownload.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            CancelRequested?.Invoke(this, EventArgs.Empty);
        };
        ResizeHandle.MouseLeftButtonDown += (_, e) =>
        {
            e.Handled = true;
            _resizing = true;
            _resizeOriginScreen = ResizeHandle.PointToScreen(e.GetPosition(ResizeHandle));
            ResizeHandle.CaptureMouse();
            ResizeStarted?.Invoke();
        };
        ResizeHandle.MouseMove += (_, e) =>
        {
            if (!_resizing)
                return;
            e.Handled = true;
            var current = ResizeHandle.PointToScreen(e.GetPosition(ResizeHandle));
            var dpi = VisualTreeHelper.GetDpi(this);
            double dx = (current.X - _resizeOriginScreen.X) / Math.Max(0.5, dpi.DpiScaleX);
            double dy = (current.Y - _resizeOriginScreen.Y) / Math.Max(0.5, dpi.DpiScaleY);
            ResizeDelta?.Invoke(dx, dy);
        };
        ResizeHandle.MouseLeftButtonUp += (_, e) =>
        {
            if (!_resizing)
                return;
            e.Handled = true;
            _resizing = false;
            ResizeHandle.ReleaseMouseCapture();
            ResizeCompleted?.Invoke();
        };
        ResizeHandle.LostMouseCapture += (_, _) =>
        {
            if (!_resizing)
                return;
            _resizing = false;
            ResizeCompleted?.Invoke();
        };
        ShowStatus(LiveTranslateCopy.Listening, working: false, progress: null, canCancel: false);
    }

    public void SetVertical(bool vertical)
    {
        TitleRow.HorizontalAlignment = HorizontalAlignment.Left;
        if (_vertical == vertical)
            return;
        _vertical = vertical;
        if (_items is { Count: > 0 } items)
            ShowCaptions(items);
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(ResizeHandle, screenPoint)
            || Hit(Buttons, screenPoint)
            || Hit(CaptionScroll, screenPoint);
    }

    static bool Hit(FrameworkElement el, Point screenPoint)
    {
        if (!el.IsVisible || el.ActualWidth < 1 || el.ActualHeight < 1)
            return false;
        try
        {
            var local = el.PointFromScreen(screenPoint);
            return local.X >= 0 && local.Y >= 0 && local.X <= el.ActualWidth && local.Y <= el.ActualHeight;
        }
        catch { return false; }
    }

    public void ShowStatus(string message, bool working, double? progress, bool canCancel)
    {
        Ui.Text(Status, message);
        Status.Visibility = string.IsNullOrWhiteSpace(message) ? Visibility.Collapsed : Visibility.Visible;
        Dot.Opacity = working ? 1 : 0.45;
        CancelDownload.Visibility = canCancel ? Visibility.Visible : Visibility.Collapsed;
        _progress = progress;
        ApplyProgress(restartIndeterminate: false);
    }

    void ApplyProgress(bool restartIndeterminate)
    {
        if (_progress is not double value)
        {
            StopIndeterminate();
            ProgressHost.Visibility = Visibility.Collapsed;
            ProgressBar.Width = 0;
            return;
        }

        ProgressHost.Visibility = Visibility.Visible;
        ProgressHost.UpdateLayout();
        if (value <= 0)
        {
            ProgressBar.Width = 0;
            StartIndeterminate(restartIndeterminate || _indeterminate == null);
            return;
        }

        StopIndeterminate();
        double width = Math.Max(0, ProgressHost.ActualWidth * Math.Clamp(value, 0, 1));
        if (width < 1)
            width = 8;
        ProgressBar.Width = width;
    }

    void StartIndeterminate(bool restart)
    {
        IndeterminateBar.Visibility = Visibility.Visible;
        if (_indeterminate != null && !restart)
            return;

        StopIndeterminate(hide: false);
        double travel = Math.Max(80, ProgressHost.ActualWidth);
        var anim = new DoubleAnimation
        {
            From = -48,
            To = travel,
            Duration = TimeSpan.FromSeconds(1.2),
            RepeatBehavior = RepeatBehavior.Forever,
            EasingFunction = new QuadraticEase { EasingMode = EasingMode.EaseInOut }
        };
        Storyboard.SetTarget(anim, IndeterminateShift);
        Storyboard.SetTargetProperty(anim, new PropertyPath(TranslateTransform.XProperty));
        _indeterminate = new Storyboard { Children = { anim } };
        _indeterminate.Begin();
    }

    void StopIndeterminate(bool hide = true)
    {
        _indeterminate?.Stop();
        _indeterminate = null;
        IndeterminateShift.X = 0;
        if (hide)
            IndeterminateBar.Visibility = Visibility.Collapsed;
    }

    readonly List<CaptionRow> _rows = new();

    public void ShowCaptions(IReadOnlyList<LiveTranslateCaption> items)
    {
        _items = items;
        if (items is null || items.Count == 0)
        {
            ClearSubtitle();
            return;
        }

        double keep = CaptionScroll.VerticalOffset;
        int? anchor = null; double within = 0;
        if (!_stickToEnd)
        {
            foreach (var row in _rows)
            {
                double y = row.Panel.TranslatePoint(new Point(0, 0), CaptionList).Y;
                if (y + row.Panel.ActualHeight <= keep) continue;
                anchor = row.Id; within = keep - y; break;
            }
        }
        _programmaticScroll = true;

        // 增量更新：识别在逐字刷新，之前每次清空重建整张表，会让所有行反复重绘，看起来在闪。
        while (_rows.Count > items.Count)
        {
            CaptionList.Children.Remove(_rows[^1].Panel);
            _rows.RemoveAt(_rows.Count - 1);
        }
        for (int i = 0; i < items.Count; i++)
        {
            bool newest = i == items.Count - 1;
            if (i < _rows.Count && _rows[i].Id == items[i].Id)
            {
                ApplyRow(_rows[i], items[i], newest);
                continue;
            }
            // Id 顺序对不上（删除或插队）：从这一行起重建，避免错位。
            while (_rows.Count > i)
            {
                CaptionList.Children.Remove(_rows[^1].Panel);
                _rows.RemoveAt(_rows.Count - 1);
            }
            var built = BuildRow(items[i], newest);
            CaptionList.Children.Add(built.Panel);
            _rows.Add(built);
        }

        CaptionScroll.UpdateLayout();
        if (_stickToEnd)
            QueueStickToEnd();
        else
        {
            var row = _rows.FirstOrDefault(r => r.Id == anchor);
            RestoreOffset(row == null ? 0 : row.Panel.TranslatePoint(new Point(0, 0), CaptionList).Y + within);
        }
    }

    public void ClearSubtitle()
    {
        _items = null;
        _rows.Clear();
        _programmaticScroll = true;
        CaptionList.Children.Clear();
        _stickToEnd = true;
        QueueStickToEnd();
    }

    public void TryWheel(int delta)
    {
        if (!CaptionScroll.IsVisible)
            return;
        double step = delta / 120.0 * ScrollLine;
        double max = Math.Max(0, CaptionScroll.ExtentHeight - CaptionScroll.ViewportHeight);
        double target = Math.Clamp(CaptionScroll.VerticalOffset - step, 0, max);
        ++_stickGeneration; _pendingStick = false;
        _stickToEnd = CaptionScrollPolicy.IsAtEnd(target, CaptionScroll.ViewportHeight, CaptionScroll.ExtentHeight);
        CaptionScroll.ScrollToVerticalOffset(target);
    }

    void OnCaptionScrollChanged(object sender, ScrollChangedEventArgs e)
    {
        if (_programmaticScroll || _pendingStick)
            return;
        _stickToEnd = CaptionScrollPolicy.IsAtEnd(
            CaptionScroll.VerticalOffset, CaptionScroll.ViewportHeight, CaptionScroll.ExtentHeight);
    }

    void OnCaptionMouseWheel(object sender, MouseWheelEventArgs e)
    {
        TryWheel(e.Delta);
        e.Handled = true;
    }

    void QueueStickToEnd()
    {
        StickToEnd();
        _pendingStick = true;
        int generation = ++_stickGeneration;
        if (Dispatcher.HasShutdownStarted || Dispatcher.HasShutdownFinished) { _pendingStick = false; return; }
        Dispatcher.BeginInvoke(() =>
        {
            if (generation != _stickGeneration)
                return;
            if (_stickToEnd)
                StickToEnd();
            _pendingStick = false;
        }, DispatcherPriority.Loaded);
    }

    void StickToEnd()
    {
        _programmaticScroll = true;
        CaptionScroll.UpdateLayout();
        CaptionScroll.ScrollToVerticalOffset(
            CaptionScrollPolicy.EndOffset(CaptionScroll.ViewportHeight, CaptionScroll.ExtentHeight));
        _programmaticScroll = false;
        _stickToEnd = true;
    }

    void RestoreOffset(double offset)
    {
        ++_stickGeneration;
        _pendingStick = false;
        _programmaticScroll = true;
        CaptionScroll.UpdateLayout();
        double max = CaptionScrollPolicy.EndOffset(CaptionScroll.ViewportHeight, CaptionScroll.ExtentHeight);
        CaptionScroll.ScrollToVerticalOffset(Math.Clamp(offset, 0, max));
        _programmaticScroll = false;
    }

    sealed class CaptionRow
    {
        public required StackPanel Panel;
        public required TextBlock Time;
        public required TextBlock Text;
        public TextBlock? Original;
        public int Id;
    }

    CaptionRow BuildRow(LiveTranslateCaption caption, bool newest)
    {
        var panel = new StackPanel { Tag = caption.Id };
        var time = new TextBlock
        {
            FontFamily = TitleText.FontFamily,
            FontSize = 11,
            Foreground = Theme.Quiet,
            Margin = new Thickness(0, 0, 0, 2),
            TextWrapping = TextWrapping.NoWrap
        };
        var text = new TextBlock
        {
            FontFamily = TitleText.FontFamily,
            TextWrapping = TextWrapping.Wrap
        };
        Ui.Text(time, caption.Timestamp);
        Ui.Text(text, caption.Primary);
        panel.Children.Add(time);
        panel.Children.Add(text);
        var row = new CaptionRow { Panel = panel, Time = time, Text = text, Id = caption.Id };
        ApplyRow(row, caption, newest);
        return row;
    }

    /// <summary>只写文本和样式，不重建控件：TextBlock.Text 赋同值不会触发重绘，字幕才不会闪。</summary>
    void ApplyRow(CaptionRow row, LiveTranslateCaption caption, bool newest)
    {
        Ui.Text(row.Time, caption.Timestamp);
        Ui.Text(row.Text, caption.Primary);
        row.Text.FontSize = newest ? (_vertical ? 15 : 16) : 13;
        row.Text.FontWeight = newest ? FontWeights.SemiBold : FontWeights.Normal;
        row.Text.Foreground = newest ? Theme.Title : Theme.Artist;
        row.Panel.Margin = new Thickness(0, 0, 0, newest ? 0 : 8);

        bool hasOriginal = !string.IsNullOrWhiteSpace(caption.Original)
            && !string.Equals(caption.Original, caption.Primary, StringComparison.Ordinal);
        if (hasOriginal)
        {
            if (row.Original is null)
            {
                row.Original = new TextBlock
                {
                    FontFamily = TitleText.FontFamily,
                    FontSize = 12,
                    Foreground = Theme.Quiet,
                    TextWrapping = TextWrapping.Wrap,
                    Margin = new Thickness(0, 2, 0, 0)
                };
                row.Panel.Children.Add(row.Original);
            }
            Ui.Text(row.Original, caption.Original ?? "");
        }
        else if (row.Original is not null)
        {
            row.Panel.Children.Remove(row.Original);
            row.Original = null;
        }
    }
}
