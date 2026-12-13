using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using DynamicIsland.Core.Formatting;
using DynamicIsland.Core.Island;
using DynamicIsland.Services;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class ExpandedMediaView : UserControl
{
    public event EventHandler? PlayPauseClicked;
    public event EventHandler? NextClicked;
    public event EventHandler? PreviousClicked;
    public event EventHandler? PreviousSessionClicked;
    public event EventHandler? NextSessionClicked;
    public event EventHandler<TimeSpan>? SeekRequested;
    TimeSpan _position;
    TimeSpan _duration;
    bool _hasTimeline;
    bool _seeking;
    ImageSource? _art;
    ImageSource? _painted;
    double _slot = MediaArtLayout.HorizontalSize;
    readonly HoverFill _previousLook = new();
    readonly HoverFill _playLook = new();
    readonly HoverFill _nextLook = new();
    IslandSkin _skin = IslandSkin.Default;

    public ExpandedMediaView()
    {
        InitializeComponent();
        var ui = new FontFamily(IslandFonts.Ui);
        Title.FontFamily = ui;
        Artist.FontFamily = ui;
        Elapsed.FontFamily = ui;
        Duration.FontFamily = ui;
        Title.Foreground = Theme.Title;
        Artist.Foreground = Theme.Artist;
        Elapsed.Foreground = Theme.Artist;
        Duration.Foreground = Theme.Quiet;
        TrackBack.Background = Theme.Track;
        Progress.Background = Theme.Title;
        SeekThumb.Fill = Theme.Title;
        Art.Fill = Theme.Placeholder;
        NotePath.Data = Geometry.Parse(Glyphs.Music);
        NotePath.Fill = Theme.Quiet;
        PreviousIcon.Data = Geometry.Parse(Glyphs.Previous);
        NextIcon.Data = Geometry.Parse(Glyphs.Next);
        PreviousIcon.Fill = Theme.Title;
        NextIcon.Fill = Theme.Title;
        Ui.Hover(Previous, _previousLook);
        Ui.Hover(Play, _playLook);
        Ui.Hover(Next, _nextLook);
        ApplySkin(IslandSkin.Default);
        Previous.MouseLeftButtonUp += (_, e) => Raise(PreviousClicked, e);
        Next.MouseLeftButtonUp += (_, e) => Raise(NextClicked, e);
        Play.MouseLeftButtonUp += (_, e) => Raise(PlayPauseClicked, e);
        Play.Cursor = Cursors.Hand;
        Play.Focusable = false;
        PrevSessionIcon.Data = Geometry.Parse(Glyphs.ChevronLeft);
        NextSessionIcon.Data = Geometry.Parse(Glyphs.ChevronRight);
        PrevSessionIcon.Stroke = Theme.Title;
        NextSessionIcon.Stroke = Theme.Title;
        SessionCountText.FontFamily = ui;
        SessionCountText.Foreground = Theme.Title;
        // 会话切换键的底色随皮肤走，在 ApplySkin 里设置。
        PrevSession.Cursor = Cursors.Hand;
        NextSession.Cursor = Cursors.Hand;
        PrevSession.Focusable = false;
        NextSession.Focusable = false;
        PrevSession.MouseLeftButtonUp += (_, e) => Raise(PreviousSessionClicked, e);
        NextSession.MouseLeftButtonUp += (_, e) => Raise(NextSessionClicked, e);
        PreviewMouseWheel += (_, e) =>
        {
            if (Switcher.Visibility != Visibility.Visible)
                return;
            e.Handled = true;
            Raise(e.Delta > 0 ? PreviousSessionClicked : NextSessionClicked, e);
        };
        Track.SizeChanged += (_, _) => ApplyProgress();
        Track.MouseLeftButtonDown += (_, e) =>
        {
            if (!_hasTimeline || _duration <= TimeSpan.Zero)
                return;
            e.Handled = true;
            _seeking = true;
            SeekThumb.Visibility = Visibility.Visible;
            TrackBack.Height = 6;
            Progress.Height = 6;
            Track.CaptureMouse();
            PreviewSeek(e.GetPosition(Track).X);
        };
        Track.MouseMove += (_, e) =>
        {
            if (!_seeking)
                return;
            e.Handled = true;
            PreviewSeek(e.GetPosition(Track).X);
        };
        Track.MouseLeftButtonUp += (_, e) =>
        {
            if (!_seeking)
                return;
            e.Handled = true;
            _seeking = false;
            SeekThumb.Visibility = Visibility.Collapsed;
            TrackBack.Height = 5;
            Progress.Height = 5;
            Track.ReleaseMouseCapture();
            var target = PreviewSeek(e.GetPosition(Track).X);
            if (target is { } pos)
                SeekRequested?.Invoke(this, pos);
        };
        Track.LostMouseCapture += (_, _) =>
        {
            _seeking = false;
            SeekThumb.Visibility = Visibility.Collapsed;
            TrackBack.Height = 5;
            Progress.Height = 5;
        };
        AutomationProperties.SetName(Play, "播放或暂停");
        AutomationProperties.SetName(Previous, "上一首");
        AutomationProperties.SetName(Next, "下一首");
    }

    public void Apply(NowPlaying now)
    {
        Ui.Text(Title, now.DisplayTitle);
        Ui.Text(Artist, string.IsNullOrWhiteSpace(now.DisplayArtist) ? " " : now.DisplayArtist);
        PlayIcon.Data = Geometry.Parse(now.IsPlaying ? Glyphs.Pause : Glyphs.Play);
        SetEnabled(Previous, now.CanPrevious);
        SetEnabled(Next, now.CanNext);
        SetEnabled(Play, now.CanToggle || now.IsOpen);
        _art = now.Art;
        PaintArt();
        bool several = now.SessionCount > 1 && now.SessionIndex > 0;
        Switcher.Visibility = several ? Visibility.Visible : Visibility.Collapsed;
        if (several)
            Ui.Text(SessionCountText, now.SessionIndex + "/" + now.SessionCount);
    }

    void PaintArt()
    {
        if (_art == null)
        {
            _painted = null;
            Art.Fill = Theme.Placeholder;
            Note.Visibility = Visibility.Visible;
            return;
        }

        if (ReferenceEquals(_art, _painted))
        {
            Note.Visibility = Visibility.Collapsed;
            return;
        }

        _painted = _art;
        Art.Fill = ArtBrush.Create(_art, _slot, _slot);
        Note.Visibility = Visibility.Collapsed;
    }

    public bool IsTrackHit(Point screenPoint)
    {
        if (!IsVisible || !Track.IsVisible || Track.ActualWidth < 1)
            return false;
        try
        {
            var local = Track.PointFromScreen(screenPoint);
            return local.X >= -6 && local.Y >= -4 && local.X <= Track.ActualWidth + 6 && local.Y <= Track.ActualHeight + 4;
        }
        catch { return false; }
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return IsTrackHit(screenPoint)
            || Hit(Previous, screenPoint)
            || Hit(Play, screenPoint)
            || Hit(Next, screenPoint)
            || (Switcher.Visibility == Visibility.Visible && (Hit(PrevSession, screenPoint) || Hit(NextSession, screenPoint)));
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

    public void SetAccent(Brush brush)
    {
        Progress.Background = brush;
        SeekThumb.Fill = brush;
    }

    TimeSpan? PreviewSeek(double x)
    {
        if (!_hasTimeline || _duration <= TimeSpan.Zero || Track.ActualWidth < 1)
            return null;
        double ratio = Math.Clamp(x / Track.ActualWidth, 0, 1);
        var pos = TimeSpan.FromTicks((long)Math.Round(_duration.Ticks * ratio));
        _position = pos;
        ApplyProgress();
        return pos;
    }

    public void SetProgress(TimeSpan position, TimeSpan duration, bool hasTimeline)
    {
        if (_seeking)
            return;
        _position = position;
        _duration = duration;
        _hasTimeline = hasTimeline;
        ApplyProgress();
    }

    void ApplyProgress()
    {
        ProgressRow.Visibility = _hasTimeline ? Visibility.Visible : Visibility.Collapsed;
        if (!_hasTimeline)
            return;
        Ui.Text(Elapsed, TimeFormat.Media(_position));
        Ui.Text(Duration, TimeFormat.Media(_duration));
        double width = Track.ActualWidth * TimeFormat.Progress(_position, _duration);
        if (double.IsNaN(width) || width < 0)
            width = 0;
        Progress.Width = width;
        SeekThumb.Margin = new Thickness(Math.Clamp(width - 5.5, 0, Math.Max(0, Track.ActualWidth - 11)), 0, 0, 0);
    }

    static void SetEnabled(Border border, bool enabled)
    {
        border.Opacity = enabled ? 1 : 0.32;
        border.IsHitTestVisible = enabled;
    }

    public void ApplySkin(IslandSkin skin)
    {
        _skin = skin;
        bool glass = AppearancePolicy.IsTranslucent(skin);
        StyleKey(Previous, _previousLook, glass, primary: false);
        StyleKey(Play, _playLook, glass, primary: true);
        StyleKey(Next, _nextLook, glass, primary: false);
        PlayIcon.Fill = glass ? Theme.Title : Theme.Ink;
        var veil = glass ? Theme.GlassKey : FrozenVeil();
        PrevSession.Background = veil;
        NextSession.Background = veil;
        SessionBadge.Background = veil;
        PrevSession.BorderBrush = glass ? Theme.GlassKeyStroke : Brushes.Transparent;
        NextSession.BorderBrush = glass ? Theme.GlassKeyStroke : Brushes.Transparent;
        SessionBadge.BorderBrush = glass ? Theme.GlassKeyStroke : Brushes.Transparent;
        PrevSession.BorderThickness = glass ? new Thickness(1) : new Thickness(0);
        NextSession.BorderThickness = glass ? new Thickness(1) : new Thickness(0);
        SessionBadge.BorderThickness = glass ? new Thickness(1) : new Thickness(0);
    }

    static void StyleKey(Border border, HoverFill fill, bool glass, bool primary)
    {
        if (glass)
        {
            fill.Normal = Theme.GlassKey;
            fill.Hover = Theme.GlassKeyHover;
            fill.Pressed = Theme.GlassKeyPress;
            border.BorderBrush = Theme.GlassKeyStroke;
            border.BorderThickness = new Thickness(1);
        }
        else if (primary)
        {
            fill.Normal = Theme.Title;
            fill.Hover = Theme.Title;
            fill.Pressed = Theme.ChipHover;
            border.BorderBrush = Brushes.Transparent;
            border.BorderThickness = new Thickness(0);
        }
        else
        {
            fill.Normal = Brushes.Transparent;
            fill.Hover = Theme.Hover;
            fill.Pressed = Theme.Chip;
            border.BorderBrush = Brushes.Transparent;
            border.BorderThickness = new Thickness(0);
        }

        Ui.Paint(border, fill);
    }

    static Brush FrozenVeil()
    {
        var veil = new SolidColorBrush(Color.FromArgb(150, 0, 0, 0));
        veil.Freeze();
        return veil;
    }

    public void SetVertical(bool vertical)
    {
        var spec = MediaArtLayout.For(vertical ? IslandOrientation.Vertical : IslandOrientation.Horizontal);
        _slot = spec.ArtSize;
        _painted = null;
        if (vertical)
        {
            TopRow.Height = new GridLength(1, GridUnitType.Star);
            Head.RowDefinitions.Clear();
            Head.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            Head.RowDefinitions.Add(new RowDefinition { Height = new GridLength(10) });
            Head.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        }
        else
        {
            TopRow.Height = new GridLength(spec.ArtSize);
            Head.RowDefinitions.Clear();
        }

        ArtCol.Width = spec.CenterArt
            ? new GridLength(1, GridUnitType.Star)
            : new GridLength(spec.ArtSize);
        GapCol.Width = spec.TrailingColumnCollapsed ? new GridLength(0) : new GridLength(14);
        MetaCol.Width = spec.TrailingColumnCollapsed
            ? new GridLength(0)
            : new GridLength(1, GridUnitType.Star);
        Grid.SetColumn(ArtHost, spec.ArtColumn);
        Grid.SetColumnSpan(ArtHost, spec.ArtSpan);
        Grid.SetRow(ArtHost, spec.ArtRow);
        Grid.SetColumn(Meta, spec.MetaColumn);
        Grid.SetColumnSpan(Meta, spec.MetaSpan);
        Grid.SetRow(Meta, spec.MetaRow);
        ArtHost.Width = spec.ArtSize;
        ArtHost.Height = spec.ArtSize;
        ArtHost.HorizontalAlignment = spec.CenterArt ? HorizontalAlignment.Center : HorizontalAlignment.Left;
        ArtHost.VerticalAlignment = spec.CenterArt ? VerticalAlignment.Center : VerticalAlignment.Top;
        Title.TextAlignment = spec.CenterArt ? TextAlignment.Center : TextAlignment.Left;
        Artist.TextAlignment = spec.CenterArt ? TextAlignment.Center : TextAlignment.Left;
        Title.HorizontalAlignment = spec.CenterArt ? HorizontalAlignment.Center : HorizontalAlignment.Stretch;
        Artist.HorizontalAlignment = spec.CenterArt ? HorizontalAlignment.Center : HorizontalAlignment.Stretch;
        PaintArt();
    }

    static void Raise(EventHandler? handler, MouseButtonEventArgs e)
    {
        e.Handled = true;
        handler?.Invoke(null, EventArgs.Empty);
    }

    static void Raise(EventHandler? handler, MouseWheelEventArgs e)
    {
        e.Handled = true;
        handler?.Invoke(null, EventArgs.Empty);
    }
}
