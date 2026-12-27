using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using Windows.UI.Core;

namespace Periscope;

/// <summary>Editing, over the whole window. Nothing is written until Save.</summary>
public sealed class EditorPanel : Grid
{
    /// <summary>A line break inside a paragraph, as the box shows it.</summary>
    private const string Break = "\u23CE";

    private readonly EditFile file;
    private readonly string path;
    private readonly Func<ContentDialog, Task<ContentDialogResult>> ask;
    private readonly Func<XamlRoot> root;
    private readonly TextBlock status = new()
    {
        TextWrapping = TextWrapping.Wrap,
        Margin = new Thickness(16, 6, 16, 8),
        Foreground = (Brush)Application.Current.Resources["SystemFillColorCautionBrush"],
    };
    private readonly TextBox? box;
    private readonly string initial = "";
    private readonly Dictionary<int, string> locks = new();
    private readonly TableView? grid;
    private readonly TextBlock name = new() { Width = 64, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBox entry = new() { PlaceholderText = "Pick a cell, type, and press Enter", IsSpellCheckEnabled = false };
    /// <summary>The cell in the entry, and what it was given.</summary>
    private (string Sheet, int Row, int Column, string Given)? held;

    public event Action? Saved;
    public event Action? Closed;
    /// <summary>Set if this file cannot be edited here after all.</summary>
    public string? Refused { get; }

    public EditorPanel(EditFile file, string path, Func<ContentDialog, Task<ContentDialogResult>> ask, Func<XamlRoot> root)
    {
        (this.file, this.path, this.ask, this.root) = (file, path, ask, root);
        Background = (Brush)Application.Current.Resources["SolidBackgroundFillColorBaseBrush"];
        TabFocusNavigation = KeyboardNavigationMode.Cycle;
        // Right clicks here are not for the file behind.
        ContextRequested += (_, e) => e.Handled = true;
        for (var i = 0; i < 5; i++)
            RowDefinitions.Add(new RowDefinition { Height = i == 3 ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });

        var header = new Grid { Padding = new Thickness(16, 10, 16, 6), ColumnSpacing = 8 };
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.Children.Add(new TextBlock
        {
            Text = "Editing " + Path.GetFileName(path),
            Style = (Style)Application.Current.Resources["SubtitleTextBlockStyle"],
            TextTrimming = TextTrimming.CharacterEllipsis,
        });
        var close = new Button { Content = "Close" };
        ToolTipService.SetToolTip(close, "Close (Ctrl+W)");
        close.Click += (_, _) => Leave(null);
        SetColumn(close, 1);
        header.Children.Add(close);
        var save = new Button { Content = "Save", Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        ToolTipService.SetToolTip(save, "Save (Ctrl+S)");
        save.Click += async (_, _) => await Write();
        SetColumn(save, 2);
        header.Children.Add(save);
        Children.Add(header);

        var note = new TextBlock
        {
            Text = "Nothing is changed until you press Save. " + file.Note,
            TextWrapping = TextWrapping.Wrap,
            Opacity = 0.65,
            Margin = new Thickness(16, 0, 16, 8),
        };
        SetRow(note, 1);
        Children.Add(note);
        SetRow(status, 4);
        Children.Add(status);

        if (file.Kind == 1)
        {
            var bar = new Grid { Padding = new Thickness(16, 0, 16, 6), ColumnSpacing = 8 };
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.Children.Add(name);
            SetColumn(entry, 1);
            bar.Children.Add(entry);
            SetRow(bar, 2);
            Children.Add(bar);
            grid = new TableView { Room = (100, 8) };
            grid.PickedChanged += Picked;
            var table = TableFile.Open(path);
            if (table == null) Refused = "The cells of this file could not be read.";
            grid.Show(table);
            grid.PreviewKeyDown += GridKey;
            grid.CharacterReceived += (_, e) =>
            {
                // Typing over a cell, as in any spreadsheet.
                if (char.IsControl(e.Character) || Down(VirtualKey.Control) || !entry.IsEnabled) return;
                Type(e.Character.ToString());
                e.Handled = true;
            };
            SetRow(grid, 3);
            Children.Add(grid);
            entry.PreviewKeyDown += EntryKey;
        }
        else
        {
            box = new TextBox
            {
                AcceptsReturn = true,
                IsSpellCheckEnabled = false,
                TextWrapping = file.Kind == 2 ? TextWrapping.Wrap : TextWrapping.NoWrap,
                BorderThickness = new Thickness(0),
                Padding = new Thickness(16, 10, 16, 10),
                FontSize = file.Kind == 2 ? 15 : 13,
            };
            if (file.Kind == 0) box.FontFamily = new FontFamily("Consolas");
            ScrollViewer.SetVerticalScrollBarVisibility(box, ScrollBarVisibility.Auto);
            ScrollViewer.SetHorizontalScrollBarVisibility(box,
                file.Kind == 2 ? ScrollBarVisibility.Disabled : ScrollBarVisibility.Auto);
            var words = file.Text;
            var shown = (file.Kind == 2 ? words.Replace("\u2028", Break) : words).Replace('\n', '\r');
            box.Text = shown;
            initial = box.Text;
            // A box that cannot hold the file as it is would change it on saving.
            if (Lines(initial) != Lines(shown))
                Refused = "This file has characters that the text box cannot keep.";
            box.PreviewKeyDown += BoxKey;
            if (file.Kind == 2)
            {
                locks = file.Locks();
                box.BeforeTextChanging += KeepParagraphs;
            }
            SetRow(box, 3);
            Children.Add(box);
        }

        PreviewKeyDown += async (_, e) =>
        {
            if (!Down(VirtualKey.Control)) return;
            if (e.Key == VirtualKey.S)
            {
                e.Handled = true;
                await Write();
            }
            else if (e.Key == VirtualKey.W)
            {
                e.Handled = true;
                Leave(null);
            }
        };
        Loaded += (_, _) =>
        {
            if (grid != null)
            {
                grid.Focus(FocusState.Programmatic);
                grid.Pick(0, 0);
            }
            else box!.Focus(FocusState.Programmatic);
        };
    }

    private static string Lines(string text) => text.Replace("\r\n", "\n").Replace('\r', '\n');

    private static bool Down(VirtualKey key) =>
        InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);

    /// <summary>A line to each paragraph; those that cannot change stay as they are.</summary>
    private void KeepParagraphs(TextBox sender, TextBoxBeforeTextChangingEventArgs e)
    {
        var (before, after) = (Lines(sender.Text).Split('\n'), Lines(e.NewText).Split('\n'));
        if (before.Length != after.Length)
        {
            e.Cancel = true;
            status.Text = "Paragraphs cannot be added, removed or joined here. Shift+Enter starts a new line.";
        }
        else if (locks.FirstOrDefault(l => l.Key < before.Length && before[l.Key] != after[l.Key]) is { Value: { } why })
        {
            e.Cancel = true;
            status.Text = why;
        }
        else status.Text = "";
    }

    private void BoxKey(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter && file.Kind == 2)
        {
            e.Handled = true;
            if (Down(VirtualKey.Shift)) box!.SelectedText = Break;
            else status.Text = "Paragraphs cannot be added here. Shift+Enter starts a new line.";
            if (Down(VirtualKey.Shift)) box!.Select(box.SelectionStart + 1, 0);
        }
        else if (e.Key == VirtualKey.Tab && !Down(VirtualKey.Control) && !Down(VirtualKey.Shift))
        {
            e.Handled = true;
            box!.SelectedText = "\t";
            box.Select(box.SelectionStart + 1, 0);
        }
    }

    // Cells.

    /// <summary>
    /// Puts what was typed into the cell it was typed for. False, with the reason
    /// shown, if it cannot go there.
    /// </summary>
    private bool Commit()
    {
        if (grid == null || held is not { } now || entry.Text == now.Given) return true;
        var typed = entry.Text;
        var (ok, answer) = file.SetCell(now.Sheet, now.Row, now.Column, typed);
        if (!ok)
        {
            status.Text = answer;
            return false;
        }
        var number = answer.StartsWith('\u0001');
        // Only the sheet in sight can be drawn on.
        if (grid.Picked?.Sheet == now.Sheet)
            grid.SetValue(now.Row, now.Column, number ? answer[1..] : answer, number);
        held = (now.Sheet, now.Row, now.Column, typed);
        status.Text = "";
        return true;
    }

    /// <summary>Another cell is picked: the last one's words go in, and its are shown.</summary>
    private void Picked()
    {
        var now = grid?.Picked;
        if (now is { } n && held is { } h && (n.Sheet, n.Row, n.Column) == (h.Sheet, h.Row, h.Column)) return;
        var kept = Commit();
        held = null;
        if (now is not { } cell)
        {
            (name.Text, entry.Text, entry.IsEnabled) = ("", "", false);
            return;
        }
        var letters = "";
        for (var c = cell.Column; c >= 0; c = c / 26 - 1) letters = (char)('A' + c % 26) + letters;
        name.Text = letters + (cell.Row + 1);
        var (ok, answer) = file.Cell(cell.Sheet, cell.Row, cell.Column);
        entry.IsEnabled = ok;
        entry.Text = ok ? answer : "";
        if (ok)
        {
            // The box keeps its own line ends; compare like with like.
            held = (cell.Sheet, cell.Row, cell.Column, entry.Text);
            // What was wrong with the last cell is still worth reading.
            if (kept) status.Text = "";
        }
        else status.Text = answer;
    }

    private void Type(string words)
    {
        entry.Focus(FocusState.Programmatic);
        entry.Text = words;
        entry.Select(entry.Text.Length, 0);
    }

    private void GridKey(object sender, KeyRoutedEventArgs e)
    {
        var shift = Down(VirtualKey.Shift);
        if (Down(VirtualKey.Control))
        {
            if (e.Key == VirtualKey.C) grid!.Copy();
            else return;
            e.Handled = true;
            return;
        }
        switch (e.Key)
        {
            case VirtualKey.Up: grid!.Move(-1, 0, shift); break;
            case VirtualKey.Down: grid!.Move(1, 0, shift); break;
            case VirtualKey.Left: grid!.Move(0, -1, shift); break;
            case VirtualKey.Right: grid!.Move(0, 1, shift); break;
            case VirtualKey.Tab: grid!.Move(0, shift ? -1 : 1, false); break;
            case VirtualKey.Enter or VirtualKey.F2:
                if (entry.IsEnabled) Type(entry.Text);
                break;
            case VirtualKey.Delete or VirtualKey.Back:
                if (entry.IsEnabled)
                {
                    entry.Text = "";
                    Commit();
                }
                break;
            default: return;
        }
        e.Handled = true;
    }

    private void EntryKey(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter)
        {
            e.Handled = true;
            if (!Commit()) return;
            grid!.Focus(FocusState.Programmatic);
            grid.Move(1, 0, false);
        }
        else if (e.Key == VirtualKey.Escape)
        {
            e.Handled = true;
            entry.Text = held?.Given ?? "";
            grid!.Focus(FocusState.Programmatic);
        }
    }

    // Saving and leaving.

    /// <summary>Gives the editor what is in the panel; why not, if it cannot take it.</summary>
    private string? Gather()
    {
        if (grid != null) return Commit() ? null : status.Text;
        if (box!.Text == initial && !file.Dirty) return null;
        var text = Lines(box.Text);
        if (file.Kind == 2) text = text.Replace(Break, "\u2028");
        return file.SetText(text);
    }

    public bool Unsaved => Gather() != null || file.Dirty;

    private async Task<bool> Write()
    {
        if (Gather() is { } refused)
        {
            status.Text = refused;
            return false;
        }
        if (!file.Dirty)
        {
            status.Text = "There is nothing new to save.";
            return true;
        }
        if (file.Save() is { } why)
        {
            await ask(new ContentDialog { Title = "Not saved", Content = why, CloseButtonText = "OK", XamlRoot = root() });
            return false;
        }
        if (grid != null)
        {
            // Read again, so that what shows is what was written.
            var at = grid.Picked;
            if (TableFile.Open(path) is { } table)
            {
                var sheet = Enumerable.Range(0, table.Sheets).FirstOrDefault(i => table.Name(i) == at?.Sheet);
                held = null;
                grid.Show(table, sheet);
                if (at is { } cell) grid.Pick(cell.Row, cell.Column);
            }
        }
        Saved?.Invoke();
        status.Text = "Saved. The file as it was is kept in Periscope's backups.";
        return true;
    }

    private void End()
    {
        grid?.Show(null);
        file.Dispose();
        Closed?.Invoke();
    }

    /// <summary>Closes the editor, asking first about changes; then does <paramref name="then"/>.</summary>
    public async void Leave(Action? then)
    {
        if (Unsaved)
        {
            var answer = await ask(new ContentDialog
            {
                Title = "Save changes?",
                Content = "Your changes are lost if they are not saved.",
                PrimaryButtonText = "Save",
                SecondaryButtonText = "Discard",
                CloseButtonText = "Keep editing",
                DefaultButton = ContentDialogButton.Primary,
                XamlRoot = root(),
            });
            if (answer == ContentDialogResult.None) return;
            if (answer == ContentDialogResult.Primary && !await Write()) return;
        }
        End();
        then?.Invoke();
    }
}
