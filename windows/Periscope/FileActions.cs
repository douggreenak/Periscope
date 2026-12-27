using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Windows.System;

namespace Periscope;

/// <summary>Commands on files with File Explorer's keys, and ways of getting to other folders.</summary>
public sealed partial class MainWindow
{
    /// <summary>One change to a file, which can be turned round.</summary>
    private abstract record Step;
    private sealed record Moved(string From, string To) : Step;
    private sealed record Made(string Path) : Step;
    private sealed record Recycled(string Path) : Step;

    private sealed record Change(string Name, List<Step> Steps);
    private sealed record Spot(string Folder, string? File, bool Grid);

    private enum Stack { New, Undo, Redo }

    private readonly Stack<Change> undo = new(), redo = new();
    private readonly Stack<Spot> back = new(), forward = new();
    private string sought = "";
    private int changing;

    /// <summary>What a command acts on: all that is highlighted in the grid, or else the file on screen.</summary>
    private List<string> Chosen()
    {
        if (InGrid) return Tiles.SelectedItems.OfType<string>().ToList();
        return CurrentFile is { } file ? new() { file } : new();
    }

    private void Toast(string text)
    {
        ToastText.Text = text;
        ToastBar.Visibility = Visibility.Visible;
        toastTimer.Stop();
        toastTimer.Start();
    }

    private readonly DispatcherTimer toastTimer = new() { Interval = TimeSpan.FromSeconds(3) };

    /// <summary>Does work on files away from the window, then shows the outcome. What was done
    /// before something went wrong can still be undone.</summary>
    private async Task Work(string name, Stack stack, Action<List<Step>> work)
    {
        var steps = new List<Step>();
        string? wrong = null;
        ++changing;
        try { await Shell.Run(() => work(steps)); }
        catch (OperationCanceledException) { }
        catch (Exception e) { wrong = e.Message; }
        finally { --changing; }
        if (steps.Count > 0)
        {
            if (stack == Stack.New) redo.Clear();
            (stack == Stack.Redo ? redo : undo).Push(new Change(name, steps));
        }
        Refresh(steps.FirstOrDefault() switch { Moved m => m.To, Made m => m.Path, _ => null });
        if (wrong != null) Toast(wrong);
        else if (steps.Count == 0) return;
        else if (stack == Stack.Redo) Toast($"Undone: {name}");
        else if (stack == Stack.Undo) Toast($"Done again: {name}");
        else if (name == "Delete") Toast("Moved to Recycle Bin. Ctrl+Z brings it back.");
    }

    /// <summary>Turns a step round, and returns the one that turns it back.</summary>
    private static Step Reverse(Step step)
    {
        switch (step)
        {
            case Moved m:
                if (Shell.Exists(m.From)) throw new IOException($"{Path.GetFileName(m.From)} is there again.");
                Shell.Move(m.To, m.From);
                return new Moved(m.To, m.From);
            case Made m:
                Shell.Recycle(IntPtr.Zero, new[] { m.Path });
                return new Recycled(m.Path);
            case Recycled r:
                Shell.Restore(r.Path);
                return new Made(r.Path);
            default: throw new InvalidOperationException();
        }
    }

    private async void StepBack(bool again)
    {
        // The change before may not have been written down yet.
        if (changing > 0) return;
        if (!(again ? redo : undo).TryPop(out var last))
        {
            Toast(again ? "Nothing to do again" : "Nothing to undo");
            return;
        }
        await StopPlaying();
        await Work(last.Name, again ? Stack.Undo : Stack.Redo, done =>
        {
            foreach (var step in Enumerable.Reverse(last.Steps)) done.Add(Reverse(step));
        });
    }

    private async void Trash()
    {
        var paths = Chosen();
        if (paths.Count == 0) return;
        await StopPlaying();
        var window = Handle;
        await Work("Delete", Stack.New, done =>
        {
            Shell.Recycle(window, paths);
            done.AddRange(paths.Where(p => !Shell.Exists(p)).Select(p => new Recycled(p)));
        });
    }

    private async void DeleteForGood()
    {
        var paths = Chosen();
        if (paths.Count == 0) return;
        var what = paths.Count == 1 ? $"“{Path.GetFileName(paths[0])}”" : $"{paths.Count} items";
        var answer = await Ask(new ContentDialog
        {
            Title = "Delete permanently?",
            Content = $"{what} will be gone for good.",
            PrimaryButtonText = "Delete",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = Root.XamlRoot,
        });
        if (answer != ContentDialogResult.Primary) return;
        await StopPlaying();
        var window = Handle;
        await Work("Delete permanently", Stack.New, _ => Shell.Delete(window, paths));
    }

    private async void Duplicate()
    {
        var paths = Chosen();
        await Work("Duplicate", Stack.New, done =>
        {
            foreach (var path in paths)
            {
                var to = Shell.Free(path);
                Shell.Copy(path, to);
                done.Add(new Made(to));
            }
        });
    }

    private async void NewFolder()
    {
        if (directory is not { } folder) return;
        if (await AskText("New folder", "Create", "New folder") is not { } name) return;
        if (name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0 || name.Trim('.', ' ').Length == 0)
        {
            Toast("A name cannot contain \\ / : * ? \" < > |");
            return;
        }
        var path = Path.Combine(folder, name);
        await Work("New folder", Stack.New, done =>
        {
            if (Shell.Exists(path)) throw new IOException($"{name} is already there.");
            Directory.CreateDirectory(path);
            done.Add(new Made(path));
        });
    }

    private async void Copy(bool cut = false)
    {
        var paths = Chosen();
        if (paths.Count == 0) return;
        try
        {
            var items = new List<IStorageItem>();
            foreach (var path in paths)
                items.Add(Directory.Exists(path)
                    ? await StorageFolder.GetFolderFromPathAsync(path)
                    : await StorageFile.GetFileFromPathAsync(path));
            var package = new DataPackage
            {
                RequestedOperation = cut ? DataPackageOperation.Move : DataPackageOperation.Copy,
            };
            package.SetStorageItems(items, false);
            Clipboard.SetContent(package);
            // So that it can still be pasted once Periscope has closed.
            Clipboard.Flush();
            var what = paths.Count == 1 ? Path.GetFileName(paths[0]) : $"{paths.Count} items";
            Toast(cut ? $"{what} will move where it is pasted" : $"Copied {what}");
        }
        catch (Exception e) { Toast(e.Message); }
    }

    private async void Paste()
    {
        if (directory is not { } folder) return;
        List<string> paths;
        bool cut;
        try
        {
            var content = Clipboard.GetContent();
            if (!content.Contains(StandardDataFormats.StorageItems))
            {
                Toast("There are no files to paste");
                return;
            }
            paths = (await content.GetStorageItemsAsync()).Select(i => i.Path).Where(p => p.Length > 0).ToList();
            cut = content.RequestedOperation == DataPackageOperation.Move;
            // Moved once, they are not where the clipboard says any more.
            if (cut) Clipboard.Clear();
        }
        catch (Exception e)
        {
            Toast(e.Message);
            return;
        }
        await Work(cut ? "Move" : "Paste", Stack.New, done =>
        {
            foreach (var path in paths)
            {
                if (cut && Shell.Same(Path.GetDirectoryName(path), folder)) continue;
                if (Shell.Same(path, folder) || Shell.Inside(folder, path))
                    throw new IOException($"{Path.GetFileName(path)} cannot go inside itself.");
                var to = Shell.Free(Path.Combine(folder, Path.GetFileName(path)));
                if (cut)
                {
                    Shell.Move(path, to);
                    done.Add(new Moved(path, to));
                }
                else
                {
                    Shell.Copy(path, to);
                    done.Add(new Made(to));
                }
            }
        });
    }

    private void CopyPath()
    {
        var paths = Chosen();
        if (paths.Count == 0) return;
        var package = new DataPackage();
        package.SetText(string.Join(Environment.NewLine, paths));
        try
        {
            Clipboard.SetContent(package);
            Clipboard.Flush();
            Toast("Copied the path");
        }
        // Another program may be holding the clipboard.
        catch (Exception e) { Toast(e.Message); }
    }

    /// <summary>Opens in the program the file's type belongs to, or asks which if that is Periscope.</summary>
    private void OpenDefault()
    {
        foreach (var path in Chosen().Take(15))
        {
            player.Pause();
            if (!Directory.Exists(path) && DefaultApps.IsOurs(Path.GetExtension(path)))
            {
                Shell.OpenWith(Handle, path);
                return;
            }
            try
            {
                System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(path) { UseShellExecute = true });
            }
            catch (System.ComponentModel.Win32Exception e)
            {
                // Nothing is set up for this type.
                const int NoAssociation = 1155, Cancelled = 1223;
                if (e.NativeErrorCode == NoAssociation) Shell.OpenWith(Handle, path);
                else if (e.NativeErrorCode != Cancelled) Toast(e.Message);
                return;
            }
        }
    }

    // Going places

    private Spot? Here() => directory is { } folder
        ? new Spot(folder, Chosen().FirstOrDefault() ?? CurrentFile, InGrid) : null;

    private void Open(string path)
    {
        var before = Here();
        ShowPath(path);
        if (before == null || Shell.Same(before.Folder, directory)) return;
        back.Push(before);
        forward.Clear();
    }

    private void Travel(bool ahead)
    {
        if (!(ahead ? forward : back).TryPop(out var place)) return;
        if (Here() is { } here) (ahead ? back : forward).Push(here);
        // By its folder, so that a highlighted folder is not gone into.
        ShowPath(place.Folder);
        var at = files.FindIndex(f => Shell.Same(f, place.File));
        if (at >= 0) Highlight(at);
        if (!place.Grid && InGrid) LeaveGrid(index);
    }

    /// <summary>Moves to a file in the grid.</summary>
    private void Highlight(int at)
    {
        index = at;
        Strip.SelectedIndex = Tiles.SelectedIndex = at;
        Tiles.ScrollIntoView(files[at]);
        UpdateTitle();
        FocusTile();
    }

    private void FocusTile() =>
        // The cell only exists once the grid has been laid out.
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
        {
            if (InGrid && !asking) (Tiles.ContainerFromIndex(index) as Control)?.Focus(FocusState.Keyboard);
        });

    private async void GoTo()
    {
        var home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        if (await AskText("Go to folder", "Go", directory ?? home) is not { } text) return;
        // Explorer copies paths with quotes round them.
        var path = Environment.ExpandEnvironmentVariables(text.Trim('"'));
        if (Shell.Exists(path)) Open(Path.GetFullPath(path));
        else Toast($"There is no {path}");
    }

    private async void Find()
    {
        if (files.Count == 0) return;
        if (await AskText("Find in this folder", "Find", sought) is not { } text) return;
        sought = text;
        FindNext();
    }

    private void FindNext()
    {
        if (sought.Length == 0)
        {
            Find();
            return;
        }
        for (var n = 1; n <= files.Count; n++)
        {
            var at = (index + n) % files.Count;
            if (!Path.GetFileName(files[at]).Contains(sought, StringComparison.CurrentCultureIgnoreCase)) continue;
            if (InGrid) Highlight(at);
            else Go(at);
            return;
        }
        Toast($"No name here has “{sought}” in it");
    }

    private void ToggleHidden()
    {
        settings.ShowHidden = !settings.ShowHidden;
        ApplyHidden();
        SaveSettings();
        Refresh();
    }

    private void ApplyHidden()
    {
        HiddenButton.IsChecked = settings.ShowHidden;
        Native.ps_show_hidden(settings.ShowHidden ? 1 : 0);
    }

    /// <summary>A question answered with a line of text; null if there was no answer.</summary>
    private async Task<string?> AskText(string title, string button, string text)
    {
        var box = new TextBox { Text = text, MinWidth = 380 };
        box.Loaded += (_, _) =>
        {
            box.Focus(FocusState.Programmatic);
            box.SelectAll();
        };
        var answer = await Ask(new ContentDialog
        {
            Title = title,
            Content = box,
            PrimaryButtonText = button,
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = Root.XamlRoot,
        });
        var wanted = box.Text.Trim();
        return answer == ContentDialogResult.Primary && wanted.Length > 0 ? wanted : null;
    }

    // Keys and the menu

    /// <summary>File Explorer's keys, the same in the grid as on a picture.</summary>
    private bool FileKey(KeyRoutedEventArgs e)
    {
        bool control = Down(VirtualKey.Control), shift = Down(VirtualKey.Shift);
        if (e.KeyStatus.IsMenuKeyDown)
        {
            // AltGr types letters; it is not a command.
            if (control) return false;
            switch (e.Key)
            {
                case VirtualKey.Up: GoUp(); return true;
                case VirtualKey.Left: Travel(false); return true;
                case VirtualKey.Right: Travel(true); return true;
                case VirtualKey.Enter: Properties(); return true;
                case VirtualKey.D: GoTo(); return true;
                default: return false;
            }
        }
        if (!control)
        {
            switch (e.Key)
            {
                case VirtualKey.Delete when shift: DeleteForGood(); return true;
                case VirtualKey.F3: FindNext(); return true;
                case VirtualKey.F4: GoTo(); return true;
                case VirtualKey.F5: Refresh(); return true;
                case VirtualKey.Back when InGrid: Travel(false); return true;
                case VirtualKey.Application:
                case VirtualKey.F10 when shift: ShowMenu(Root, null); return true;
                default: return false;
            }
        }
        // Words or cells picked out are what Ctrl+C is for.
        var reading = Reading && (TextView.Visibility == Visibility.Visible
            ? TextView.SelectionLength > 0
            : PageView.Document.Selection.Length != 0);
        var cells = !InGrid && Sheet.Visibility == Visibility.Visible && Sheet.HasPicked;
        switch (e.Key)
        {
            case VirtualKey.A when InGrid: Tiles.SelectAll(); return true;
            case VirtualKey.C when shift: CopyPath(); return true;
            case VirtualKey.C when reading || cells: return false;
            case VirtualKey.C or VirtualKey.Insert: Copy(); return true;
            case VirtualKey.X: Copy(cut: true); return true;
            case VirtualKey.V: Paste(); return true;
            case VirtualKey.Z: StepBack(shift); return true;
            case VirtualKey.Y: StepBack(true); return true;
            case VirtualKey.D: Trash(); return true;
            case VirtualKey.N when shift: NewFolder(); return true;
            case VirtualKey.L: GoTo(); return true;
            case VirtualKey.F: Find(); return true;
            case VirtualKey.R: Refresh(); return true;
            case VirtualKey.Enter: OpenDefault(); return true;
            case (VirtualKey)188: ShowSettings(); return true;
            default: return false;
        }
    }

    private void Properties()
    {
        if (Chosen().FirstOrDefault() is { } path) Shell.Properties(Handle, path);
    }

    private void WireFiles()
    {
        toastTimer.Tick += (_, _) =>
        {
            toastTimer.Stop();
            ToastBar.Visibility = Visibility.Collapsed;
        };
        DefaultButton.Click += (_, _) => OpenDefault();
        GoToButton.Click += (_, _) => GoTo();
        FindButton.Click += (_, _) => Find();
        OpenFileButton.Click += (_, _) => ChooseFile();
        OpenFolderButton.Click += (_, _) => ChooseFolder();
        AboutButton.Click += (_, _) => ShowAbout();
        HiddenButton.Click += (_, _) => ToggleHidden();
        SettingsButton.Click += (_, _) => ShowSettings();
        Tiles.SelectionChanged += (_, _) =>
        {
            // Buttons act on what is highlighted, however that came to be.
            if (!InGrid || Tiles.SelectedIndex < 0 || Tiles.SelectedIndex >= files.Count) return;
            index = Tiles.SelectedIndex;
            UpdateTitle();
        };
        foreach (var place in new FrameworkElement[] { Strip, Tiles, Stage })
            place.ContextRequested += OnMenu;
        // Its own menu would come first.
        TextView.ContextFlyout = null;
        TextView.ContextMenuOpening += (_, e) => e.Handled = true;
        PageView.ContextFlyout = null;
        PageView.ContextMenuOpening += (_, e) => e.Handled = true;
        PageView.SelectionFlyout = null;
        // The mouse's own back and forward buttons.
        Root.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, e) =>
        {
            var pressed = e.GetCurrentPoint(Root).Properties.PointerUpdateKind;
            if (asking || pressed is not (PointerUpdateKind.XButton1Pressed or PointerUpdateKind.XButton2Pressed)) return;
            Travel(pressed == PointerUpdateKind.XButton2Pressed);
        }), handledEventsToo: true);
    }

    private void OnMenu(UIElement sender, ContextRequestedEventArgs e)
    {
        var source = e.OriginalSource as FrameworkElement;
        // A key asks from the cell, the pointer from what is drawn in it.
        var file = source?.DataContext as string ?? (source as ContentControl)?.Content as string;
        if (sender != Stage)
        {
            var at = file == null ? -1 : files.IndexOf(file);
            if (at < 0)
            {
                // Beside the files: about the folder.
                e.Handled = true;
                ShowFolderMenu(Root, e.TryGetPosition(Root, out var beside) ? beside : null);
                return;
            }
            if (at >= 0 && !InGrid) Go(at);
            // Within a longer highlight the commands are for all of it.
            else if (at >= 0 && !Tiles.SelectedItems.Contains(file)) Tiles.SelectedIndex = at;
        }
        e.Handled = true;
        ShowMenu(Root, e.TryGetPosition(Root, out var point) ? point : null);
    }

    private MenuFlyout? openMenu;

    /// <summary>Keys in a menu pass through the window too, where they would be commands.</summary>
    private bool InMenu(KeyRoutedEventArgs e) =>
        openMenu is { IsOpen: true } || e.OriginalSource is MenuFlyoutItemBase or MenuFlyoutPresenter;

    private static void Item(MenuFlyout menu, string text, string glyph, string key, Action action, bool enabled)
    {
        var item = new MenuFlyoutItem { Text = text, KeyboardAcceleratorTextOverride = key, IsEnabled = enabled };
        if (glyph.Length > 0) item.Icon = new FontIcon { Glyph = glyph };
        item.Click += (_, _) => action();
        menu.Items.Add(item);
    }

    /// <summary>Where no file is: what can be done with the folder.</summary>
    private void ShowFolderMenu(FrameworkElement on, Windows.Foundation.Point? at)
    {
        var menu = new MenuFlyout();
        openMenu = menu;
        Item(menu, "Open file…", "\uE8E5", "Ctrl+O", ChooseFile, true);
        Item(menu, "Open folder…", "\uE838", "Ctrl+Shift+O", ChooseFolder, true);
        if (directory != null)
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            Item(menu, "Paste", "\uE77F", "Ctrl+V", Paste, true);
            Item(menu, "New folder…", "\uE8F4", "Ctrl+Shift+N", NewFolder, true);
            menu.Items.Add(new MenuFlyoutSeparator());
            Item(menu, "Folder above", "\uE74A", "Alt+Up", GoUp, UpButton.IsEnabled);
            Item(menu, "List again", "\uE72C", "F5", () => Refresh(), true);
        }
        menu.ShowAt(on, at ?? new Windows.Foundation.Point(on.ActualWidth / 2, on.ActualHeight / 3));
    }

    private void ShowMenu(FrameworkElement on, Windows.Foundation.Point? at)
    {
        var some = Chosen().Count > 0;
        if (!some)
        {
            ShowFolderMenu(on, at);
            return;
        }
        var menu = new MenuFlyout();
        openMenu = menu;
        void Add(string text, string glyph, string key, Action action, bool enabled = true) =>
            Item(menu, text, glyph, key, action, enabled);
        if (!InGrid && PageView.Visibility == Visibility.Visible && PageView.Document.Selection.Length != 0)
        {
            Add("Copy text", "\uE8C8", "Ctrl+C", () => PageView.Document.Selection.Copy());
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        if (!InGrid && Sheet.Visibility == Visibility.Visible && Sheet.HasPicked)
        {
            Add("Copy cells", "\uE8C8", "Ctrl+C", Sheet.Copy);
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        if (!InGrid && TextView.Visibility == Visibility.Visible && TextView.SelectionLength > 0)
        {
            Add("Copy text", "", "Ctrl+C", () => TextView.CopySelectionToClipboard());
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        Add("Open in default program", "\uE8A7", "Ctrl+Enter", OpenDefault, some);
        Add("Open with…", "", "", OpenWith, some);
        Add("Show in Explorer", "\uE838", "", ShowInExplorer, some);
        Add("Export…", "\uEDE1", "Ctrl+E", Export, some);
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Cut", "\uE8C6", "Ctrl+X", () => Copy(cut: true), some);
        Add("Copy", "\uE8C8", "Ctrl+C", () => Copy(), some);
        Add("Paste", "\uE77F", "Ctrl+V", Paste);
        Add("Copy path", "", "Ctrl+Shift+C", CopyPath, some);
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Duplicate", "", "", Duplicate, some);
        Add("Rename…", "\uE8AC", "F2", Rename, some);
        Add("New folder…", "\uE8F4", "Ctrl+Shift+N", NewFolder);
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Delete", "\uE74D", "Del", Trash, some);
        Add(undo.TryPeek(out var last) ? $"Undo {last.Name.ToLowerInvariant()}" : "Undo", "\uE7A7", "Ctrl+Z",
            () => StepBack(false), undo.Count > 0);
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Properties", "\uE946", "Alt+Enter", Properties, some);
        menu.ShowAt(on, at ?? new Windows.Foundation.Point(on.ActualWidth / 2, on.ActualHeight / 3));
    }

    private void ShowInExplorer()
    {
        if (Chosen().FirstOrDefault() is { } file) Shell.ShowInExplorer(file);
    }
}
