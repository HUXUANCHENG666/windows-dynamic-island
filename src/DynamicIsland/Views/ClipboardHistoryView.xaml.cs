using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using DynamicIsland.Core.Clipboard;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class ClipboardHistoryView : UserControl
{
    public event EventHandler? CloseRequested;
    public event EventHandler? ClearRequested;
    public event EventHandler<ClipboardEntry>? CopyRequested;
    public event EventHandler<ClipboardEntry>? TranslateRequested;
    public event EventHandler<int>? RemoveRequested;

    static readonly Brush HistoryAccent = Freeze(Color.FromRgb(0xA7, 0x8B, 0xFA));
    static readonly Brush RowBg = Freeze(Color.FromArgb(0x1E, 0xFF, 0xFF, 0xFF));
    static readonly Brush RowHover = Freeze(Color.FromArgb(0x30, 0xFF, 0xFF, 0xFF));

    public ClipboardHistoryView()
    {
        InitializeComponent();
        var font = new FontFamily(IslandFonts.Ui);
        TitleText.FontFamily = font;
        CountText.FontFamily = font;
        ClearText.FontFamily = font;
        CloseText.FontFamily = font;
        EmptyTitle.FontFamily = font;
        EmptyHint.FontFamily = font;

        TitleText.Foreground = Theme.Title;
        CountText.Foreground = Theme.Artist;
        ClearText.Foreground = Theme.Title;
        CloseText.Foreground = Theme.Title;
        EmptyTitle.Foreground = Theme.Title;
        EmptyHint.Foreground = Theme.Artist;
        AccentDot.Fill = HistoryAccent;
        EmptyState.Background = RowBg;

        Ui.Hover(ClearButton, Theme.Chip, Theme.ChipHover);
        Ui.Hover(CloseButton, Theme.Chip, Theme.ChipHover);

        ClearButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; ClearRequested?.Invoke(this, EventArgs.Empty); };
        CloseButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; CloseRequested?.Invoke(this, EventArgs.Empty); };

        Render(Array.Empty<ClipboardEntry>());
    }

    public void SetVertical(bool vertical)
    {
        EmptyHint.FontSize = vertical ? 11 : 11.5;
    }

    public void TryWheel(int delta)
    {
        if (HistoryScroll.Visibility != Visibility.Visible || HistoryScroll.ScrollableHeight <= 0)
            return;
        double next = Math.Clamp(HistoryScroll.VerticalOffset - delta / 120.0 * 44, 0, HistoryScroll.ScrollableHeight);
        HistoryScroll.ScrollToVerticalOffset(next);
    }

    public bool IsScrollHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(HeaderButtons, screenPoint) || Hit(HistoryScroll, screenPoint);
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

    public void Render(IReadOnlyList<ClipboardEntry> entries)
    {
        Ui.Text(CountText, entries.Count > 0 ? $"{entries.Count} 条" : "");
        ClearButton.Visibility = entries.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        if (entries.Count == 0)
        {
            EmptyState.Visibility = Visibility.Visible;
            HistoryScroll.Visibility = Visibility.Collapsed;
            return;
        }

        EmptyState.Visibility = Visibility.Collapsed;
        HistoryScroll.Visibility = Visibility.Visible;
        HistoryList.Children.Clear();
        foreach (var entry in entries)
            HistoryList.Children.Add(BuildRow(entry));
    }

    UIElement BuildRow(ClipboardEntry entry)
    {
        var font = TitleText.FontFamily;
        var row = new Border
        {
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(11, 9, 8, 9),
            Margin = new Thickness(0, 0, 0, 7),
            Background = RowBg,
            ToolTip = entry.Preview
        };

        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var textPanel = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 8, 0) };
        textPanel.Children.Add(new TextBlock
        {
            Text = entry.Preview,
            FontFamily = font,
            FontSize = 12.5,
            Foreground = Theme.Title,
            TextTrimming = TextTrimming.CharacterEllipsis
        });
        textPanel.Children.Add(new TextBlock
        {
            Text = entry.CapturedUtc.ToLocalTime().ToString("HH:mm:ss") + $" · {entry.Text.Length} 字",
            FontFamily = font,
            FontSize = 10.5,
            Foreground = Theme.Quiet
        });
        Grid.SetColumn(textPanel, 0);

        var transBtn = new Border
        {
            MinWidth = 32,
            MinHeight = 30,
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(9, 5, 9, 5),
            Margin = new Thickness(0, 0, 4, 0),
            VerticalAlignment = VerticalAlignment.Center,
            ToolTip = "直接翻译这条内容",
            Child = new TextBlock { Text = "译", FontFamily = font, FontSize = 11.5, Foreground = HistoryAccent, FontWeight = FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center }
        };
        Ui.Hover(transBtn, Theme.Chip, Theme.ChipHover);
        transBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; TranslateRequested?.Invoke(this, entry); };
        Grid.SetColumn(transBtn, 1);

        var copyBtn = new Border
        {
            MinHeight = 30,
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(10, 5, 10, 5),
            Margin = new Thickness(0, 0, 4, 0),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = "复制", FontFamily = font, FontSize = 11.5, Foreground = Theme.Title, VerticalAlignment = VerticalAlignment.Center }
        };
        Ui.Hover(copyBtn, Theme.Chip, Theme.ChipHover);
        copyBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; CopyRequested?.Invoke(this, entry); };
        Grid.SetColumn(copyBtn, 2);

        var delBtn = new Border
        {
            Width = 30,
            Height = 30,
            CornerRadius = new CornerRadius(15),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = "×", FontFamily = font, FontSize = 15, Foreground = Theme.Artist, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center }
        };
        Ui.Hover(delBtn, Brushes.Transparent, Theme.ChipHover);
        delBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; RemoveRequested?.Invoke(this, entry.Id); };
        Grid.SetColumn(delBtn, 3);

        grid.Children.Add(textPanel);
        grid.Children.Add(transBtn);
        grid.Children.Add(copyBtn);
        grid.Children.Add(delBtn);
        row.Child = grid;

        row.MouseEnter += (_, _) => row.Background = RowHover;
        row.MouseLeave += (_, _) => row.Background = RowBg;
        return row;
    }

    static SolidColorBrush Freeze(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }
}
