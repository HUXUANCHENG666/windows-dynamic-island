using System.Collections.Specialized;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using DynamicIsland.Core.Shelf;
using DynamicIsland.Visuals;

namespace DynamicIsland.Views;

public partial class ShelfView : UserControl
{
    public event EventHandler? CloseRequested;
    public event EventHandler? ClearRequested;
    public event EventHandler? CopyAllRequested;
    public event EventHandler<string>? RemoveRequested;
    public event EventHandler<string>? CopyOneRequested;
    public event EventHandler<string>? StatusMessage;

    static readonly Brush DropAccent = Freeze(Color.FromRgb(0x63, 0xD2, 0xFF));
    static readonly Brush DropBg = Freeze(Color.FromArgb(0x28, 0x63, 0xD2, 0xFF));
    static readonly Brush DropBorder = Freeze(Color.FromArgb(0x80, 0x63, 0xD2, 0xFF));
    static readonly Brush RowBg = Freeze(Color.FromArgb(0x1E, 0xFF, 0xFF, 0xFF));
    static readonly Brush RowHover = Freeze(Color.FromArgb(0x30, 0xFF, 0xFF, 0xFF));

    Point _dragOrigin;
    string? _dragCandidatePath;

    public ShelfView()
    {
        InitializeComponent();
        var font = new FontFamily(IslandFonts.Ui);
        TitleText.FontFamily = font;
        CountText.FontFamily = font;
        CopyAllText.FontFamily = font;
        ClearText.FontFamily = font;
        CloseText.FontFamily = font;
        EmptyTitle.FontFamily = font;
        EmptyHint.FontFamily = font;

        TitleText.Foreground = Theme.Title;
        CountText.Foreground = Theme.Artist;
        CopyAllText.Foreground = Theme.Title;
        ClearText.Foreground = Theme.Title;
        CloseText.Foreground = Theme.Title;
        EmptyTitle.Foreground = Theme.Title;
        EmptyHint.Foreground = Theme.Artist;
        AccentDot.Fill = DropAccent;

        EmptyState.Background = RowBg;
        EmptyState.BorderBrush = Theme.Hairline;

        Ui.Hover(CopyAllButton, Theme.Chip, Theme.ChipHover);
        Ui.Hover(ClearButton, Theme.Chip, Theme.ChipHover);
        Ui.Hover(CloseButton, Theme.Chip, Theme.ChipHover);

        CopyAllButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; CopyAllRequested?.Invoke(this, EventArgs.Empty); };
        ClearButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; ClearRequested?.Invoke(this, EventArgs.Empty); };
        CloseButton.MouseLeftButtonUp += (_, e) => { e.Handled = true; CloseRequested?.Invoke(this, EventArgs.Empty); };

        Render(Array.Empty<ShelfItem>(), dragHover: false);
    }

    public void SetVertical(bool vertical)
    {
        EmptyHint.FontSize = vertical ? 11 : 11.5;
    }

    public void TryWheel(int delta)
    {
        if (ItemScroll.Visibility != Visibility.Visible || ItemScroll.ScrollableHeight <= 0)
            return;
        double next = Math.Clamp(ItemScroll.VerticalOffset - delta / 120.0 * 44, 0, ItemScroll.ScrollableHeight);
        ItemScroll.ScrollToVerticalOffset(next);
    }

    public bool IsInteractiveHit(Point screenPoint)
    {
        if (!IsVisible)
            return false;
        return Hit(HeaderButtons, screenPoint) || Hit(ItemScroll, screenPoint) || Hit(EmptyState, screenPoint);
    }

    public void Render(IReadOnlyList<ShelfItem> items, bool dragHover)
    {
        Ui.Text(CountText, items.Count > 0 ? $"{items.Count} 项" : "");
        CopyAllButton.Visibility = items.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        ClearButton.Visibility = items.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        if (items.Count == 0)
        {
            EmptyState.Visibility = Visibility.Visible;
            ItemScroll.Visibility = Visibility.Collapsed;
            EmptyState.Background = dragHover ? DropBg : RowBg;
            EmptyState.BorderBrush = dragHover ? DropBorder : Theme.Hairline;
            Ui.Text(EmptyTitle, dragHover ? "松手放入灵动岛暂存" : "把文件或图片拖到灵动岛上暂存");
            return;
        }

        EmptyState.Visibility = Visibility.Collapsed;
        ItemScroll.Visibility = Visibility.Visible;
        ItemList.Children.Clear();
        foreach (var item in items)
            ItemList.Children.Add(BuildRow(item));
    }

    UIElement BuildRow(ShelfItem item)
    {
        var font = TitleText.FontFamily;
        var row = new Border
        {
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(11, 9, 8, 9),
            Margin = new Thickness(0, 0, 0, 7),
            Background = RowBg,
            Cursor = Cursors.SizeAll,
            ToolTip = $"{item.FullPath}\n按住拖动可拖出到其他窗口"
        };

        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var badge = new Border
        {
            Width = 26,
            Height = 26,
            CornerRadius = new CornerRadius(7),
            Background = Theme.Chip,
            Margin = new Thickness(0, 0, 8, 0),
            Child = new TextBlock
            {
                Text = TagFor(item),
                FontFamily = font,
                FontSize = 9.5,
                FontWeight = FontWeights.SemiBold,
                Foreground = DropAccent,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center
            }
        };
        Grid.SetColumn(badge, 0);

        var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 8, 0) };
        info.Children.Add(new TextBlock
        {
            Text = item.Name,
            FontFamily = font,
            FontSize = 12.5,
            FontWeight = FontWeights.Medium,
            Foreground = Theme.Title,
            TextTrimming = TextTrimming.CharacterEllipsis
        });
        info.Children.Add(new TextBlock
        {
            Text = ShelfStore.FormatSize(item.SizeBytes, item.IsDirectory) + " · 拖出或复制",
            FontFamily = font,
            FontSize = 10.5,
            Foreground = Theme.Quiet,
            TextTrimming = TextTrimming.CharacterEllipsis
        });
        Grid.SetColumn(info, 1);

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
        copyBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; CopyOneRequested?.Invoke(this, item.FullPath); };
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
        delBtn.MouseLeftButtonUp += (_, e) => { e.Handled = true; RemoveRequested?.Invoke(this, item.FullPath); };
        Grid.SetColumn(delBtn, 3);

        grid.Children.Add(badge);
        grid.Children.Add(info);
        grid.Children.Add(copyBtn);
        grid.Children.Add(delBtn);
        row.Child = grid;

        row.MouseEnter += (_, _) => row.Background = RowHover;
        row.MouseLeave += (_, _) => row.Background = RowBg;
        row.PreviewMouseLeftButtonDown += (_, e) =>
        {
            if (copyBtn.IsMouseOver || delBtn.IsMouseOver)
                return;
            _dragOrigin = e.GetPosition(row);
            _dragCandidatePath = item.FullPath;
        };
        row.PreviewMouseMove += (_, e) =>
        {
            if (e.LeftButton != MouseButtonState.Pressed || _dragCandidatePath != item.FullPath)
                return;
            var pos = e.GetPosition(row);
            double dx = Math.Abs(pos.X - _dragOrigin.X);
            double dy = Math.Abs(pos.Y - _dragOrigin.Y);
            bool isTouch = e.StylusDevice != null;
            if (isTouch)
            {
                // 触屏下垂直滑动优先交给 ScrollViewer 滚动，横向拖出超过 18 DIP 才启动文件拖出。
                if (dx < 18 || dx <= dy * 1.4)
                    return;
            }
            else if (dx < 6 && dy < 6)
            {
                return;
            }
            _dragCandidatePath = null;
            if (!File.Exists(item.FullPath) && !Directory.Exists(item.FullPath))
            {
                StatusMessage?.Invoke(this, "原文件已不存在或被移动");
                return;
            }
            try
            {
                var files = new StringCollection { item.FullPath };
                var data = new DataObject();
                data.SetFileDropList(files);
                DragDrop.DoDragDrop(row, data, DragDropEffects.Copy | DragDropEffects.Link);
            }
            catch { }
        };
        row.PreviewMouseLeftButtonUp += (_, _) => _dragCandidatePath = null;

        return row;
    }

    static string TagFor(ShelfItem item)
    {
        if (item.IsDirectory) return "DIR";
        string ext = Path.GetExtension(item.Name).TrimStart('.').ToUpperInvariant();
        if (ext.Length == 0) return "FILE";
        return ext.Length > 4 ? ext[..4] : ext;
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

    static SolidColorBrush Freeze(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }
}
