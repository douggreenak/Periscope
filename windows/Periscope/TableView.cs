using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.System;
using Windows.UI.Core;

namespace Periscope;

/// <summary>
/// A spreadsheet as a grid. Only the cells in sight have anything on screen for
/// them, and those are used again as the sheet scrolls.
/// </summary>
public sealed class TableView : Grid
{
    private const double RowHeight = 24;
    private const double Character = 7.2;

    private readonly Canvas canvas = new() { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    private readonly ScrollBar across = new() { Orientation = Orientation.Horizontal, IndicatorMode = ScrollingIndicatorMode.MouseIndicator };
    private readonly ScrollBar down = new() { Orientation = Orientation.Vertical, IndicatorMode = ScrollingIndicatorMode.MouseIndicator };
    private readonly StackPanel tabs = new() { Orientation = Orientation.Horizontal, Spacing = 2 };
    private readonly TextBlock notice = new() { Opacity = 0.65, VerticalAlignment = VerticalAlignment.Center };
    private readonly Grid foot = new() { Padding = new Thickness(8, 4, 8, 4), ColumnSpacing = 12 };

    private readonly List<TextBlock> words = new();
    private readonly List<Rectangle> boxes = new();
    private int wordsUsed, boxesUsed;

    private TableFile? table;
    private int sheet, rows;
    /// <summary>Where each column starts, and where the last one ends.</summary>
    private double[] edges = { 0 };
    private double gutter = 40;
    private readonly Dictionary<int, (string Text, bool Number)[]> cache = new();
    /// <summary>Where a drag began and where it is now.</summary>
    private (int Row, int Column)? from, to;
    private bool dragging;

    public TableView()
    {
        RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Children.Add(canvas);
        SetColumn(down, 1);
        Children.Add(down);
        SetRow(across, 1);
        Children.Add(across);
        foot.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        foot.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        foot.Children.Add(new ScrollViewer
        {
            Content = tabs,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden,
            HorizontalScrollMode = ScrollMode.Auto,
            VerticalScrollMode = ScrollMode.Disabled,
        });
        SetColumn(notice, 1);
        foot.Children.Add(notice);
        SetRow(foot, 2);
        SetColumnSpan(foot, 2);
        Children.Add(foot);
        IsTabStop = true;
        UseSystemFocusVisuals = false;

        across.ValueChanged += (_, _) => Draw();
        down.ValueChanged += (_, _) => Draw();
        canvas.SizeChanged += (_, _) =>
        {
            canvas.Clip = new RectangleGeometry { Rect = new Rect(0, 0, canvas.ActualWidth, canvas.ActualHeight) };
            Bounds();
            Draw();
        };
        canvas.PointerWheelChanged += Wheel;
        canvas.PointerPressed += Press;
        canvas.PointerMoved += Drag;
        canvas.PointerReleased += (_, e) =>
        {
            dragging = false;
            canvas.ReleasePointerCapture(e.Pointer);
        };
    }

    public bool HasPicked => to != null;

    /// <summary>Told of the cell picked.</summary>
    public event Action? PickedChanged;
    /// <summary>Cells changed since the table was read, by sheet, row and column.</summary>
    private readonly Dictionary<(int, int, int), (string Text, bool Number)> changed = new();
    /// <summary>Empty rows and columns past the end, to type into while editing.</summary>
    public (int Rows, int Columns) Room;

    /// <summary>The sheet's name and the cell the next keys go to.</summary>
    public (string Sheet, int Row, int Column)? Picked =>
        to is { } at && table != null ? (table.Name(sheet), at.Row, at.Column) : null;

    public void Pick(int row, int column)
    {
        from = to = (row, column);
        Reveal((row, column));
        PickedChanged?.Invoke();
    }

    /// <summary>Shows text in a cell of the sheet in sight.</summary>
    public void SetValue(int row, int column, string text, bool number)
    {
        changed[(sheet, row, column)] = (text, number);
        cache.Remove(row);
        Draw();
    }

    public void Show(TableFile? shown, int at = 0)
    {
        changed.Clear();
        table?.Dispose();
        table = shown;
        tabs.Children.Clear();
        var count = table?.Sheets ?? 0;
        for (var i = 0; count > 1 && i < count; i++)
        {
            var index = i;
            var tab = new ToggleButton { Content = table!.Name(i), IsTabStop = false };
            tab.Click += (_, _) => ShowSheet(index);
            tabs.Children.Add(tab);
        }
        ShowSheet(Math.Clamp(at, 0, Math.Max(0, count - 1)));
    }

    private void ShowSheet(int index)
    {
        sheet = index;
        rows = (table?.Rows(sheet) ?? 0) + Room.Rows;
        cache.Clear();
        from = to = null;
        var held = table?.Columns(sheet) ?? 0;
        var columns = held + Room.Columns;
        edges = new double[columns + 1];
        for (var c = 0; c < columns; c++)
            edges[c + 1] = edges[c] + Math.Round((c < held ? table!.Width(sheet, c) : 10) * Character + 20);
        gutter = Math.Round(Math.Max(2, Math.Max(rows, 1).ToString().Length) * Character + 18);
        for (var i = 0; i < tabs.Children.Count; i++)
            ((ToggleButton)tabs.Children[i]).IsChecked = i == sheet;
        notice.Text = table == null ? "" :
            table.Cut(sheet) ? "Only the start of this sheet is shown" :
            rows == 0 ? "This sheet is empty" : "";
        foot.Visibility = tabs.Children.Count > 0 || notice.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        across.Value = down.Value = 0;
        Bounds();
        Draw();
        PickedChanged?.Invoke();
    }

    /// <summary>Tells the scroll bars how much there is to scroll over.</summary>
    private void Bounds()
    {
        void Set(ScrollBar bar, double all, double page)
        {
            bar.Maximum = Math.Max(0, all - page);
            bar.ViewportSize = page;
            bar.LargeChange = page * 0.9;
            bar.Visibility = bar.Maximum > 0.5 ? Visibility.Visible : Visibility.Collapsed;
        }
        Set(across, edges[^1], Math.Max(0, canvas.ActualWidth - gutter));
        Set(down, rows * RowHeight, Math.Max(0, canvas.ActualHeight - RowHeight));
    }

    private static Brush Themed(string name) => (Brush)Application.Current.Resources[name];

    private void Box(double x, double y, double width, double height, Brush brush, int layer)
    {
        if (width <= 0 || height <= 0) return;
        if (boxesUsed == boxes.Count)
        {
            boxes.Add(new Rectangle { IsHitTestVisible = false });
            canvas.Children.Add(boxes[^1]);
        }
        var box = boxes[boxesUsed++];
        box.Visibility = Visibility.Visible;
        (box.Width, box.Height, box.Fill) = (width, height, brush);
        Canvas.SetLeft(box, x);
        Canvas.SetTop(box, y);
        Canvas.SetZIndex(box, layer);
    }

    /// <summary>Words in a cell, cut to what shows past the headings.</summary>
    private void Write(string text, double x, double y, double width, TextAlignment side, Brush brush, int layer,
        double leftmost = 0, double topmost = 0)
    {
        if (wordsUsed == words.Count)
        {
            words.Add(new TextBlock
            {
                FontSize = 13,
                Height = RowHeight,
                Padding = new Thickness(8, 3, 8, 0),
                TextTrimming = TextTrimming.CharacterEllipsis,
                TextWrapping = TextWrapping.NoWrap,
                IsHitTestVisible = false,
            });
            canvas.Children.Add(words[^1]);
        }
        var block = words[wordsUsed++];
        block.Visibility = Visibility.Visible;
        (block.Text, block.Width, block.TextAlignment, block.Foreground) = (text, width, side, brush);
        var cutLeft = Math.Clamp(leftmost - x, 0, width);
        var cutTop = Math.Clamp(topmost - y, 0, RowHeight);
        block.Clip = cutLeft > 0 || cutTop > 0
            ? new RectangleGeometry { Rect = new Rect(cutLeft, cutTop, width - cutLeft, RowHeight - cutTop) }
            : null;
        Canvas.SetLeft(block, x);
        Canvas.SetTop(block, y);
        Canvas.SetZIndex(block, layer);
    }

    private (string Text, bool Number)[] Row(int row)
    {
        if (cache.TryGetValue(row, out var known)) return known;
        if (cache.Count > 500) cache.Clear();
        var found = table!.Row(sheet, row);
        foreach (var ((s, r, column), value) in changed)
        {
            if (s != sheet || r != row) continue;
            if (column >= found.Length)
            {
                var had = found.Length;
                Array.Resize(ref found, column + 1);
                for (var i = had; i < column; i++) found[i] = ("", false);
            }
            found[column] = value;
        }
        return cache[row] = found;
    }

    private static string Letters(int column)
    {
        var name = "";
        for (var n = column; n >= 0; n = n / 26 - 1) name = (char)('A' + n % 26) + name;
        return name;
    }

    private void Draw()
    {
        wordsUsed = boxesUsed = 0;
        var (width, height) = (canvas.ActualWidth, canvas.ActualHeight);
        if (table != null && width > 0 && height > 0)
        {
            var (left, top) = (Math.Round(across.Value), Math.Round(down.Value));
            var columns = edges.Length - 1;
            var firstRow = (int)(top / RowHeight);
            var lastRow = Math.Min(rows, (int)((top + height) / RowHeight) + 1);
            var first = Array.BinarySearch(edges, left);
            first = Math.Max(0, first >= 0 ? first : ~first - 1);
            var ink = Themed("TextFillColorPrimaryBrush");
            var dim = Themed("TextFillColorSecondaryBrush");
            var line = Themed("DividerStrokeColorDefaultBrush");
            var head = Themed("SubtleFillColorSecondaryBrush");
            var picked = new SolidColorBrush(Windows.UI.Color.FromArgb(70, 54, 133, 227));

            for (var r = firstRow; r < lastRow; r++)
            {
                var y = RowHeight + r * RowHeight - top;
                var cells = Row(r);
                for (var c = first; c < columns && gutter + edges[c] - left < width; c++)
                {
                    var x = gutter + edges[c] - left;
                    var w = edges[c + 1] - edges[c];
                    if (from is { } a && to is { } b &&
                        r >= Math.Min(a.Row, b.Row) && r <= Math.Max(a.Row, b.Row) &&
                        c >= Math.Min(a.Column, b.Column) && c <= Math.Max(a.Column, b.Column))
                    {
                        var shown = Math.Max(x, gutter);
                        var under = Math.Max(y, RowHeight);
                        Box(shown, under, x + w - shown, y + RowHeight - under, picked, 0);
                    }
                    if (c < cells.Length && cells[c].Text.Length > 0)
                        Write(cells[c].Text, x, y, w, cells[c].Number ? TextAlignment.Right : TextAlignment.Left,
                            ink, 1, gutter, RowHeight);
                    if (x + w - 1 >= gutter) Box(x + w - 1, Math.Max(y, RowHeight), 1, y + RowHeight - Math.Max(y, RowHeight), line, 0);
                }
                if (y + RowHeight - 1 >= RowHeight)
                    Box(gutter, y + RowHeight - 1, Math.Min(edges[^1] - left, width - gutter), 1, line, 0);
                // The row's number, which stays at the left.
                if (y + RowHeight > RowHeight)
                {
                    var under = Math.Max(y, RowHeight);
                    Box(0, under, gutter, y + RowHeight - under, head, 2);
                    Box(0, y + RowHeight - 1, gutter, 1, line, 2);
                    Write((r + 1).ToString(), 0, y, gutter, TextAlignment.Right, dim, 3, 0, RowHeight);
                }
            }
            Box(0, 0, width, RowHeight, head, 2);
            for (var c = first; c < columns && gutter + edges[c] - left < width; c++)
            {
                var x = gutter + edges[c] - left;
                var w = edges[c + 1] - edges[c];
                Write(Letters(c), x, 0, w, TextAlignment.Center, dim, 3, gutter);
                if (x + w - 1 >= gutter) Box(x + w - 1, 0, 1, RowHeight, line, 3);
            }
            Box(0, RowHeight - 1, width, 1, line, 4);
            Box(gutter - 1, 0, 1, height, line, 4);
        }
        for (var i = wordsUsed; i < words.Count; i++) words[i].Visibility = Visibility.Collapsed;
        for (var i = boxesUsed; i < boxes.Count; i++) boxes[i].Visibility = Visibility.Collapsed;
    }

    private void Wheel(object sender, PointerRoutedEventArgs e)
    {
        var at = e.GetCurrentPoint(canvas).Properties;
        var by = -at.MouseWheelDelta / 120.0 * RowHeight * 3;
        var shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);
        if (at.IsHorizontalMouseWheel) across.Value -= by;
        else if (shift) across.Value += by;
        else down.Value += by;
        e.Handled = true;
    }

    private (int Row, int Column)? CellAt(Point point)
    {
        var columns = edges.Length - 1;
        if (rows == 0 || columns == 0) return null;
        var row = (int)((point.Y - RowHeight + down.Value) / RowHeight);
        var x = point.X - gutter + across.Value;
        var column = Array.BinarySearch(edges, x);
        column = column >= 0 ? column : ~column - 1;
        return (Math.Clamp(row, 0, rows - 1), Math.Clamp(column, 0, columns - 1));
    }

    private void Press(object sender, PointerRoutedEventArgs e)
    {
        Focus(FocusState.Programmatic);
        var point = e.GetCurrentPoint(canvas);
        if (!point.Properties.IsLeftButtonPressed || CellAt(point.Position) is not { } here) return;
        var shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);
        if (!shift || from == null) from = here;
        to = here;
        dragging = canvas.CapturePointer(e.Pointer);
        e.Handled = true;
        Draw();
        PickedChanged?.Invoke();
    }

    private void Drag(object sender, PointerRoutedEventArgs e)
    {
        if (!dragging || CellAt(e.GetCurrentPoint(canvas).Position) is not { } here || here == to) return;
        to = here;
        Reveal(here);
    }

    /// <summary>Scrolls so that a cell is in sight.</summary>
    private void Reveal((int Row, int Column) cell)
    {
        var top = cell.Row * RowHeight;
        down.Value = Math.Min(top, Math.Max(down.Value, top + 2 * RowHeight - canvas.ActualHeight));
        across.Value = Math.Min(edges[cell.Column],
            Math.Max(across.Value, edges[cell.Column + 1] + gutter - canvas.ActualWidth));
        Draw();
    }

    public void Unpick()
    {
        from = to = null;
        Draw();
    }

    public void Move(int byRows, int byColumns, bool stretch)
    {
        var columns = edges.Length - 1;
        if (rows == 0 || columns == 0) return;
        var next = to is { } at
            ? (Math.Clamp(at.Row + byRows, 0, rows - 1), Math.Clamp(at.Column + byColumns, 0, columns - 1))
            : (0, 0);
        if (!stretch || from == null) from = next;
        to = next;
        Reveal(next);
        PickedChanged?.Invoke();
    }

    public void ScrollRows(int count) => down.Value += count * RowHeight;

    public void ScrollPage(int way) => down.Value += way * down.LargeChange;

    public void ScrollToEnd(bool end) => down.Value = end ? down.Maximum : 0;

    public void SelectAll()
    {
        if (rows == 0 || edges.Length < 2) return;
        (from, to) = ((0, 0), (rows - 1, edges.Length - 2));
        Draw();
    }

    /// <summary>The picked cells with tabs between, as other spreadsheets take them.</summary>
    public void Copy()
    {
        if (table == null || from is not { } a || to is not { } b) return;
        var out_ = new System.Text.StringBuilder();
        var (first, last) = (Math.Min(a.Row, b.Row), Math.Max(a.Row, b.Row));
        var (left, right) = (Math.Min(a.Column, b.Column), Math.Max(a.Column, b.Column));
        for (var r = first; r <= last; r++)
        {
            var cells = Row(r);
            for (var c = left; c <= right; c++)
            {
                if (c > left) out_.Append('\t');
                if (c < cells.Length) out_.Append(cells[c].Text);
            }
            if (first != last) out_.Append("\r\n");
        }
        var data = new DataPackage();
        data.SetText(out_.ToString());
        Clipboard.SetContent(data);
    }
}
