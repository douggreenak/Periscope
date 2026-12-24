using System.Diagnostics;
using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Storage;
using Windows.Storage.FileProperties;
using Windows.Storage.Pickers;
using Windows.System;
using Windows.UI.Core;

namespace Periscope;

public sealed partial class MainWindow : Window
{
    private readonly Loader loader;
    private readonly List<string> files = new();
    private readonly DispatcherTimer timer = new();
    private readonly MediaPlayer player = new();
    private int index;
    /// <summary>1 after moving forwards, -1 after moving back.</summary>
    private int direction = 1;
    /// <summary>Bumped on every change of picture, so late results are dropped.</summary>
    private int generation;
    private Picture? picture;
    private WriteableBitmap? bitmap;
    private int frame;
    /// <summary>The picture on screen stands in for a larger one.</summary>
    private bool isPreview;
    /// <summary>Which change of picture the full version has arrived for.</summary>
    private int sharp;
    /// <summary>Which change of picture has reached the screen.</summary>
    private int shown;
    /// <summary>The keypress being handled is a held key repeating.</summary>
    private bool repeating;
    /// <summary>Waits for flipping to pause before the slower work.</summary>
    private readonly DispatcherTimer settle = new() { Interval = TimeSpan.FromMilliseconds(150) };
    /// <summary>Screen-sized pictures made ready for flipping.</summary>
    private const int FlipAhead = 24, FlipBehind = 4;
    private readonly SemaphoreSlim thumbnailSlots = new(Math.Clamp(Environment.ProcessorCount / 2, 2, 6));
    /// <summary>Each with the state of the file it was made from.</summary>
    private readonly Dictionary<string, (ImageSource Image, string Stamp)> thumbnails = new();
    private readonly Settings settings = Settings.Load();
    private readonly DispatcherTimer slideshow = new() { Interval = TimeSpan.FromSeconds(4) };
    /// <summary>Changes to a folder come in bursts; this waits for them to settle.</summary>
    private readonly DispatcherTimer rescan = new() { Interval = TimeSpan.FromMilliseconds(300) };
    private FileSystemWatcher? watcher;
    private string? directory;
    private string shownStamp = "";
    private int turns;
    private Windows.Foundation.Point? dragFrom;

    public MainWindow(Loader loader, string? path)
    {
        this.loader = loader;
        InitializeComponent();
        SystemBackdrop = new MicaBackdrop();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleBar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Periscope.ico"));
        Player.SetMediaPlayer(player);
        player.MediaFailed += (_, _) => DispatcherQueue.TryEnqueue(() =>
        {
            if (CurrentFile is { } file && Native.KindOf(file) == Kind.Video)
                ShowMessage("Windows cannot play this video. A codec may be missing.");
        });
        timer.Tick += (_, _) => NextFrame();
        settle.Tick += (_, _) => Settled();
        slideshow.Tick += (_, _) =>
        {
            // A video plays to its end before the show moves on.
            var playing = player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing;
            if (Player.Visibility != Visibility.Visible || !playing) Go(index + 1);
        };
        rescan.Tick += (_, _) =>
        {
            rescan.Stop();
            Refresh();
        };
        Wire();
        RestoreWindow();
        WireUpdates();
        ShowMessage("Press Ctrl+O, or drop a picture, video or folder here.");
        Root.Loaded += (_, _) =>
        {
            Root.Focus(FocusState.Programmatic);
            if (path != null) Open(path);
            CheckForUpdatesSoon();
        };
    }

    private IntPtr Handle => WinRT.Interop.WindowNative.GetWindowHandle(this);

    private string? CurrentFile => index >= 0 && index < files.Count ? files[index] : null;

    private bool InGrid => Tiles.Visibility == Visibility.Visible;

    private bool IsFullScreen => AppWindow.Presenter.Kind == AppWindowPresenterKind.FullScreen;

    private void RestoreWindow()
    {
        if (settings.Width >= 360 && settings.Height >= 240)
            AppWindow.Resize(new Windows.Graphics.SizeInt32(settings.Width, settings.Height));
        if (settings.Maximized && AppWindow.Presenter is OverlappedPresenter presenter)
            presenter.Maximize();
        SortName.IsChecked = settings.Sort == SortOrder.Name;
        SortDate.IsChecked = settings.Sort == SortOrder.Date;
        SortSize.IsChecked = settings.Sort == SortOrder.Size;
        SortReverse.IsChecked = settings.Descending;
        ApplyLayout();
        AppWindow.Closing += (_, _) => SaveSettings();
    }

    private void SaveSettings()
    {
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            settings.Maximized = presenter.State == OverlappedPresenterState.Maximized;
            if (presenter.State == OverlappedPresenterState.Restored)
                (settings.Width, settings.Height) = (AppWindow.Size.Width, AppWindow.Size.Height);
        }
        settings.Save();
    }

    /// <summary>Shows the panels that suit what is on screen.</summary>
    private void ApplyLayout()
    {
        var full = IsFullScreen;
        TitleBar.Visibility = Bar.Visibility = full ? Visibility.Collapsed : Visibility.Visible;
        // In full screen the row lies over the picture, and shows only while
        // the pointer is near the bottom.
        Root.Background = new SolidColorBrush(full ? Microsoft.UI.Colors.Black : Microsoft.UI.Colors.Transparent);
        Grid.SetRow(Strip, full ? 2 : 3);
        Strip.VerticalAlignment = VerticalAlignment.Bottom;
        Strip.Background = full
            ? (Brush)Application.Current.Resources["SolidBackgroundFillColorBaseBrush"]
            : null;
        Strip.Visibility = settings.Thumbnails && !InGrid && (!full || revealed)
            ? Visibility.Visible : Visibility.Collapsed;
        var details = settings.Details && !slideshow.IsEnabled && !InGrid;
        Details.Visibility = details ? Visibility.Visible : Visibility.Collapsed;
        // The panel sits beside the picture, not over it.
        Stage.Margin = new Thickness(0, 0, details ? Details.Width : 0, 0);
    }

    /// <summary>The pointer is near the bottom in full screen.</summary>
    private bool revealed;

    private void Wire()
    {
        FullButton.Click += (_, _) => ToggleFullScreen();
        Root.PointerMoved += (_, e) =>
        {
            if (!IsFullScreen) return;
            var near = e.GetCurrentPoint(Root).Position.Y > Root.ActualHeight - 110;
            if (near == revealed) return;
            revealed = near;
            ApplyLayout();
            // It was not laid out while hidden.
            if (near && CurrentFile is { } file) Strip.ScrollIntoView(file);
        };
        OpenButton.Click += (_, _) => ChooseFile();
        PreviousButton.Click += (_, _) => Go(index - 1);
        NextButton.Click += (_, _) => Go(index + 1);
        GridButton.Click += (_, _) => ToggleGrid();
        SlideshowButton.Click += (_, _) => ToggleSlideshow();
        RenameButton.Click += (_, _) => Rename();
        OpenWithButton.Click += (_, _) => OpenWith();
        HelpButton.Click += (_, _) => ShowShortcuts();
        SortName.Click += (_, _) => SortBy(SortOrder.Name);
        SortDate.Click += (_, _) => SortBy(SortOrder.Date);
        SortSize.Click += (_, _) => SortBy(SortOrder.Size);
        SortReverse.Click += (_, _) =>
        {
            settings.Descending = SortReverse.IsChecked;
            Refresh();
        };
        Tiles.DoubleTapped += (_, e) =>
        {
            // Only on a picture, not on the space around them.
            if ((e.OriginalSource as FrameworkElement)?.DataContext is string)
                LeaveGrid(Tiles.SelectedIndex);
        };
        Tiles.ContainerContentChanging += (_, e) => FillThumbnail(e);
        Scroller.ViewChanged += (_, _) => UpdateTitle();
        StripButton.Click += (_, _) => ToggleStrip();
        DetailsButton.Click += (_, _) => ToggleDetails();
        Strip.ItemClick += (_, e) => Go(files.IndexOf((string)e.ClickedItem));
        Strip.ContainerContentChanging += (_, e) => FillThumbnail(e);
        RotateButton.Click += (_, _) => Rotate(1);
        DeleteButton.Click += (_, _) => Trash();
        FitButton.Click += (_, _) => Fit();
        ActualButton.Click += (_, _) => ActualSize();
        FullScreenButton.Click += (_, _) => ToggleFullScreen();
        CopyButton.Click += (_, _) => Copy();
        ShowButton.Click += (_, _) =>
        {
            if (CurrentFile is { } file) Process.Start("explorer.exe", $"/select,\"{file}\"");
        };

        // Preview: arrows must reach us before the scroller or buttons use them.
        Root.PreviewKeyDown += OnKey;
        Root.DragOver += (_, e) => e.AcceptedOperation = DataPackageOperation.Copy;
        Root.Drop += async (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var items = await e.DataView.GetStorageItemsAsync();
            if (items.Count > 0) Open(items[0].Path);
        };

        Scroller.SizeChanged += (_, _) => Fit();
        Surface.DoubleTapped += (_, _) => ToggleFullScreen();
        Surface.PointerWheelChanged += (_, e) =>
        {
            var point = e.GetCurrentPoint(Scroller);
            var factor = point.Properties.MouseWheelDelta > 0 ? 1.2f : 1 / 1.2f;
            ZoomTo(Scroller.ZoomFactor * factor, point.Position);
            e.Handled = true;
        };
        Surface.PointerPressed += (_, e) =>
        {
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse) return;
            dragFrom = e.GetCurrentPoint(Scroller).Position;
            Surface.CapturePointer(e.Pointer);
        };
        Surface.PointerMoved += (_, e) =>
        {
            if (dragFrom is not { } from) return;
            var to = e.GetCurrentPoint(Scroller).Position;
            Scroller.ChangeView(
                Scroller.HorizontalOffset + from.X - to.X,
                Scroller.VerticalOffset + from.Y - to.Y, null, true);
            dragFrom = to;
        };
        Surface.PointerReleased += (_, e) =>
        {
            dragFrom = null;
            Surface.ReleasePointerCapture(e.Pointer);
        };
    }

    private static bool Down(VirtualKey key) =>
        InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);

    private void OnKey(object sender, KeyRoutedEventArgs e)
    {
        // A dialog's keys pass through here too: typing in one is not a command.
        if (asking) return;
        var handled = true;
        var video = Player.Visibility == Visibility.Visible;
        // Every picture passed gets seen: a held key waits for the screen.
        var flips = !InGrid && !Down(VirtualKey.Control) && !Down(VirtualKey.Shift) && !video &&
            e.Key is VirtualKey.Left or VirtualKey.Right or VirtualKey.PageUp or
                VirtualKey.PageDown or VirtualKey.Back or VirtualKey.Space;
        repeating = flips && e.KeyStatus.WasKeyDown;
        if (repeating && shown != generation)
        {
            e.Handled = true;
            return;
        }
        if (InGrid && !Down(VirtualKey.Control))
        {
            // Arrows move about the grid; act on the highlighted file.
            if (Tiles.SelectedIndex >= 0) index = Tiles.SelectedIndex;
            switch (e.Key)
            {
                case VirtualKey.Enter: LeaveGrid(Tiles.SelectedIndex); break;
                case VirtualKey.G or VirtualKey.Escape: ToggleGrid(); break;
                case VirtualKey.Delete: Trash(); break;
                case VirtualKey.F2: Rename(); break;
                case VirtualKey.F or VirtualKey.F11: ToggleFullScreen(); break;
                case VirtualKey.F1: ShowShortcuts(); break;
                default: handled = false; break;
            }
        }
        else if (Down(VirtualKey.Control))
        {
            if (e.Key == VirtualKey.O) ChooseFile();
            else if (e.Key == VirtualKey.C) Copy();
            else if (e.Key == VirtualKey.W)
            {
                // Closing from code does not raise the event that saves.
                SaveSettings();
                Close();
            }
            else handled = false;
        }
        else switch (e.Key)
        {
            case VirtualKey.Left when video && Down(VirtualKey.Shift): Seek(-5); break;
            case VirtualKey.Right when video && Down(VirtualKey.Shift): Seek(5); break;
            case VirtualKey.G: ToggleGrid(); break;
            case VirtualKey.S or VirtualKey.F5: ToggleSlideshow(); break;
            case VirtualKey.M: player.IsMuted = !player.IsMuted; break;
            case VirtualKey.L: player.IsLoopingEnabled = !player.IsLoopingEnabled; break;
            case VirtualKey.F2: Rename(); break;
            case VirtualKey.F1: ShowShortcuts(); break;
            // The key with ? and / on it.
            case (VirtualKey)191 when Down(VirtualKey.Shift): ShowShortcuts(); break;
            case VirtualKey.Escape when slideshow.IsEnabled: ToggleSlideshow(); break;
            case VirtualKey.Left or VirtualKey.PageUp or VirtualKey.Back: Go(index - 1); break;
            case VirtualKey.Right or VirtualKey.PageDown: Go(index + 1); break;
            case VirtualKey.Home: Go(0); break;
            case VirtualKey.End: Go(files.Count - 1); break;
            case VirtualKey.Space:
                if (Player.Visibility == Visibility.Visible)
                {
                    if (player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing) player.Pause();
                    else player.Play();
                }
                else Go(index + 1);
                break;
            case VirtualKey.Add or (VirtualKey)187: ZoomTo(Scroller.ZoomFactor * 1.25f, null); break;
            case VirtualKey.Subtract or (VirtualKey)189: ZoomTo(Scroller.ZoomFactor * 0.8f, null); break;
            case VirtualKey.Number0 or VirtualKey.NumberPad0: Fit(); break;
            case VirtualKey.Number1 or VirtualKey.NumberPad1: ActualSize(); break;
            case VirtualKey.R: Rotate(Down(VirtualKey.Shift) ? 3 : 1); break;
            case VirtualKey.F or VirtualKey.F11: ToggleFullScreen(); break;
            case VirtualKey.Escape when IsFullScreen:
                ToggleFullScreen(); break;
            case VirtualKey.Delete: Trash(); break;
            case VirtualKey.T: ToggleStrip(); break;
            case VirtualKey.I: ToggleDetails(); break;
            default: handled = false; break;
        }
        repeating = false;
        e.Handled = handled;
    }

    private void Open(string path)
    {
        StopSlideshow();
        if (Native.OpenFolder(path, settings.Sort, settings.Descending) is not { } folder)
        {
            ShowMessage($"Cannot open {Path.GetFileName(path)}.");
            return;
        }
        files.Clear();
        files.AddRange(folder.Files);
        index = folder.Index;
        var isFolder = Directory.Exists(path);
        Watch(isFolder ? Path.GetFullPath(path) : Path.GetDirectoryName(CurrentFile ?? path));
        SetFiles();
        Show();
        // A folder opens as a grid, a file as that picture.
        if (isFolder && files.Count > 0) EnterGrid();
    }

    private void SetFiles()
    {
        Strip.ItemsSource = files.ToList();
        Tiles.ItemsSource = files.ToList();
    }

    /// <summary>Follows files being added, removed and written to.</summary>
    private void Watch(string? folder)
    {
        watcher?.Dispose();
        watcher = null;
        directory = folder;
        if (folder == null) return;
        try
        {
            watcher = new FileSystemWatcher(folder)
            {
                NotifyFilter = NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.Size,
            };
        }
        catch (Exception e) when (e is ArgumentException or IOException)
        {
            return;
        }
        void Changed(object sender, object e) => DispatcherQueue.TryEnqueue(() =>
        {
            rescan.Stop();
            rescan.Start();
        });
        watcher.Created += Changed;
        watcher.Deleted += Changed;
        watcher.Changed += Changed;
        watcher.Renamed += Changed;
        watcher.EnableRaisingEvents = true;
    }

    /// <summary>Changes when a file is written to, so copies of its contents go stale.</summary>
    private static string Stamp(string path)
    {
        var info = new FileInfo(path);
        return info.Exists ? $"{info.LastWriteTimeUtc.Ticks} {info.Length}" : "";
    }

    /// <summary>Lists the folder again, staying on <paramref name="keep"/> or else the current file.</summary>
    private void Refresh(string? keep = null)
    {
        if (directory == null ||
            Native.OpenFolder(directory, settings.Sort, settings.Descending) is not { } folder)
            return;
        var before = CurrentFile;
        var wanted = keep ?? before;
        var found = folder.Files.FindIndex(f => string.Equals(f, wanted, StringComparison.OrdinalIgnoreCase));
        var changed = !files.SequenceEqual(folder.Files);
        files.Clear();
        files.AddRange(folder.Files);
        // If the current file has gone, stay at its place in the order.
        index = found >= 0 ? found : Math.Clamp(index, 0, Math.Max(files.Count - 1, 0));
        if (changed) SetFiles();
        else
        {
            Redraw(Strip);
            Redraw(Tiles);
        }
        var inGrid = InGrid;
        var rewritten = CurrentFile is { } file && Stamp(file) != shownStamp;
        if (CurrentFile != before || (rewritten && !inGrid))
        {
            Show();
            if (inGrid) EnterGrid();
        }
        else
        {
            Strip.SelectedIndex = Tiles.SelectedIndex = index;
            UpdateTitle();
        }
    }

    /// <summary>Makes again any thumbnail on screen whose file has been written to.</summary>
    private void Redraw(ListViewBase list)
    {
        for (var i = 0; i < files.Count; i++)
        {
            if (list.ContainerFromIndex(i) is not SelectorItem { ContentTemplateRoot: Grid cell }) continue;
            if (thumbnails.TryGetValue(files[i], out var known) && known.Stamp != Stamp(files[i]))
                _ = LoadThumbnail((Image)cell.Children[1], files[i]);
        }
    }

    private void SortBy(SortOrder order)
    {
        settings.Sort = order;
        Refresh();
    }

    private void UpdateTitle()
    {
        if (CurrentFile is not { } file) return;
        var name = Path.GetFileName(file);
        TitleText.Text = name;
        Title = $"{name} - Periscope";
        var count = $"{index + 1} of {files.Count}";
        if (!InGrid && Scroller.Visibility == Visibility.Visible && !isPreview &&
            bitmap != null && Photo.Width > 0)
            count += $" · {Math.Round(Photo.Width * Scroller.ZoomFactor * Density / bitmap.PixelWidth * 100)}%";
        CountText.Text = count;
    }

    private void EnterGrid()
    {
        if (files.Count == 0) return;
        StopSlideshow();
        loader.ReadAhead(Array.Empty<string>());
        settle.Stop();
        ++generation;
        timer.Stop();
        player.Pause();
        player.Source = null;
        Stage.Visibility = Visibility.Collapsed;
        Tiles.Visibility = Visibility.Visible;
        ApplyLayout();
        Tiles.SelectedIndex = index;
        Tiles.ScrollIntoView(Tiles.SelectedItem);
        UpdateTitle();
        // The cell only exists once the grid has been laid out.
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            (Tiles.ContainerFromIndex(index) as Control)?.Focus(FocusState.Keyboard));
    }

    private void HideGrid()
    {
        if (!InGrid) return;
        Tiles.Visibility = Visibility.Collapsed;
        Stage.Visibility = Visibility.Visible;
        ApplyLayout();
        Root.Focus(FocusState.Programmatic);
    }

    private void LeaveGrid(int chosen)
    {
        if (chosen < 0 || chosen >= files.Count) return;
        index = chosen;
        // The last picture viewed must not flash up while this one loads.
        picture = null;
        Photo.Source = null;
        Show();
    }

    private void ToggleGrid()
    {
        if (InGrid) LeaveGrid(Tiles.SelectedIndex >= 0 ? Tiles.SelectedIndex : index);
        else EnterGrid();
    }

    private void ToggleSlideshow()
    {
        if (slideshow.IsEnabled)
        {
            StopSlideshow();
            return;
        }
        if (files.Count < 2) return;
        if (InGrid) LeaveGrid(Tiles.SelectedIndex);
        slideshow.Start();
        if (!IsFullScreen) ToggleFullScreen();
        ApplyLayout();
        Root.Focus(FocusState.Programmatic);
    }

    private void StopSlideshow()
    {
        if (!slideshow.IsEnabled) return;
        slideshow.Stop();
        if (IsFullScreen) ToggleFullScreen();
        ApplyLayout();
    }

    private async void Rename()
    {
        if (CurrentFile is not { } file) return;
        // Only the name is edited: losing the extension by accident would
        // leave a file that nothing recognises.
        var extension = Path.GetExtension(file);
        var name = Path.GetFileNameWithoutExtension(file);
        var box = new TextBox { Text = name };
        var panel = new StackPanel { Spacing = 8, MinWidth = 320 };
        panel.Children.Add(box);
        if (extension.Length > 0)
            panel.Children.Add(new TextBlock { Text = $"The extension {extension} is kept.", Opacity = 0.6 });
        box.Loaded += (_, _) =>
        {
            box.Focus(FocusState.Programmatic);
            box.SelectAll();
        };
        var dialog = new ContentDialog
        {
            Title = "Rename",
            Content = panel,
            PrimaryButtonText = "Rename",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = Root.XamlRoot,
        };
        if (await Ask(dialog) != ContentDialogResult.Primary) return;
        var wanted = box.Text.Trim();
        if (wanted.Length == 0 || wanted == name) return;
        if (wanted.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
        {
            await Tell("Cannot rename", "A name cannot contain \\ / : * ? \" < > |");
            return;
        }
        var target = Path.Combine(Path.GetDirectoryName(file)!, wanted + extension);
        try
        {
            player.Source = null;
            // Refuses to replace another file.
            File.Move(file, target);
            Refresh(target);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            await Tell("Cannot rename", e.Message);
        }
    }

    private bool asking;

    /// <summary>Shows a dialog; only one may be open at a time.</summary>
    private async Task<ContentDialogResult> Ask(ContentDialog dialog)
    {
        if (asking) return ContentDialogResult.None;
        asking = true;
        slideshow.Stop();
        try { return await dialog.ShowAsync(); }
        finally { asking = false; }
    }

    private Task Tell(string title, string message) => Ask(new ContentDialog
    {
        Title = title,
        Content = message,
        CloseButtonText = "OK",
        XamlRoot = Root.XamlRoot,
    });

    private async void ShowShortcuts()
    {
        const string text = """
            ← →   Previous, next
            Home, End   First, last
            G   Grid of thumbnails
            + −, mouse wheel   Zoom
            0, 1   Fit window, actual size
            R, Shift+R   Rotate
            F   Full screen
            S, F5   Slideshow
            T, I   Thumbnails, details
            Space   Play or pause, or next picture
            Shift+← →   Skip 5 seconds of video
            M, L   Mute, repeat video
            F2   Rename
            Delete   Move to Recycle Bin
            Ctrl+O, Ctrl+C   Open, copy
            """;
        await Ask(new ContentDialog
        {
            Title = "Keyboard shortcuts",
            Content = new ScrollViewer { Content = new TextBlock { Text = text, LineHeight = 24 } },
            CloseButtonText = "Close",
            XamlRoot = Root.XamlRoot,
        });
    }

    private void Seek(int seconds)
    {
        var session = player.PlaybackSession;
        var to = session.Position + TimeSpan.FromSeconds(seconds);
        session.Position = to < TimeSpan.Zero ? TimeSpan.Zero : to;
    }

    private void OpenWith()
    {
        if (CurrentFile is { } file) Shell.OpenWith(Handle, file);
    }

    private void Go(int target)
    {
        if (files.Count == 0 || InGrid) return;
        if (Math.Abs(target - index) == 1) direction = target - index;
        var wrapped = ((target % files.Count) + files.Count) % files.Count;
        if (wrapped == index) return;
        index = wrapped;
        Show();
    }

    private void ShowOnly(FrameworkElement element)
    {
        foreach (var candidate in new FrameworkElement[] { Scroller, Player, Message })
            candidate.Visibility = candidate == element ? Visibility.Visible : Visibility.Collapsed;
    }

    private void ShowMessage(string text)
    {
        Message.Text = text;
        ShowOnly(Message);
    }

    /// <summary>
    /// Puts the current file on screen: at once with whatever is ready, and in
    /// full once no other change follows.
    /// </summary>
    private void Show()
    {
        var wanted = ++generation;
        settle.Stop();
        timer.Stop();
        player.Pause();
        player.Source = null;
        HideGrid();
        shownStamp = CurrentFile is { } onScreen ? Stamp(onScreen) : "";
        // Nothing but the pictures coming up should compete with this one.
        loader.Prefetch(Array.Empty<string>());

        if (CurrentFile is not { } file)
        {
            Title = TitleText.Text = "Periscope";
            CountText.Text = "";
            DetailRows.Children.Clear();
            ShowMessage("No pictures left in this folder.");
            return;
        }
        UpdateTitle();
        ReadAhead();
        Strip.SelectedIndex = index;
        Strip.ScrollIntoView(file, ScrollIntoViewAlignment.Default);
        // Once the row is laid out, bring the current thumbnail to the middle.
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            (Strip.ContainerFromIndex(index) as ListViewItem)?.StartBringIntoView(
                new BringIntoViewOptions { HorizontalAlignmentRatio = 0.5, AnimationDesired = false }));

        if (Native.KindOf(file) == Kind.Video)
        {
            picture = null;
            Photo.Source = null;
            ShowOnly(Scroller);
            shown = wanted;
        }
        else if (loader.QuickReady(file) is { } ready)
            ShowQuick(ready.Picture, ready.Complete, wanted);
        else
            MakeQuick(file, wanted);

        // Starting videos and full decodes would only be thrown away while the
        // key is still down.
        if (repeating) settle.Start();
        else Settled();
    }

    private async void MakeQuick(string file, int wanted)
    {
        var made = await loader.QuickAsync(file);
        if (wanted != generation) return;
        if (made is { } quick) ShowQuick(quick.Picture, quick.Complete, wanted);
        // The full load says what is wrong.
        else LoadFull(wanted);
    }

    private void ShowQuick(Picture quick, bool complete, int wanted)
    {
        if (sharp == wanted) return;
        if (complete)
        {
            Present(quick, wanted);
            return;
        }
        shown = wanted;
        isPreview = true;
        picture = quick;
        frame = 0;
        turns = 0;
        ShowOnly(Scroller);
        Draw();
        Fit();
        NoteTiming("preview");
    }

    private void Settled()
    {
        settle.Stop();
        if (InGrid || CurrentFile is not { } file) return;
        ShowDetails();
        if (Native.KindOf(file) == Kind.Video)
        {
            player.Source = MediaSource.CreateFromUri(new Uri(file));
            ShowOnly(Player);
            return;
        }
        if (loader.QuickReady(file) is not { Complete: true }) LoadFull(generation);
        Prefetch();
    }

    private async void LoadFull(int wanted)
    {
        if (CurrentFile is not { } file) return;
        try
        {
            var loaded = await loader.LoadAsync(file);
            if (wanted != generation || sharp == wanted) return;
            Present(loaded, wanted);
        }
        catch (Exception e)
        {
            if (wanted != generation) return;
            shown = wanted;
            picture = null;
            ShowMessage(e is InvalidDataException ? e.Message : "This file could not be shown.");
        }
    }

    private void Present(Picture loaded, int wanted)
    {
        sharp = shown = wanted;
        isPreview = false;
        picture = loaded;
        frame = 0;
        turns = 0;
        ShowOnly(Scroller);
        Draw();
        Fit();
        UpdateTitle();
        NoteTiming("picture");
        if (loaded.Frames.Count > 1)
        {
            timer.Interval = TimeSpan.FromMilliseconds(loaded.Frames[0].DelayMs);
            timer.Start();
        }
    }

    private static void NoteTiming(string what)
    {
        if (Environment.GetEnvironmentVariable("PERISCOPE_TIMING") == null) return;
        var ms = (DateTime.Now - Process.GetCurrentProcess().StartTime).TotalMilliseconds;
        File.AppendAllText(Path.Combine(Path.GetTempPath(), "periscope-timing.log"),
            $"{what} ready {ms:F0} ms after start{Environment.NewLine}");
    }

    /// <summary>Has the pictures coming up made ready, mostly in the direction of travel.</summary>
    private void ReadAhead()
    {
        var wanted = new List<string>();
        var seen = new HashSet<int>();
        for (var step = 0; step <= FlipAhead + FlipBehind; step++)
        {
            var distance = step <= FlipAhead ? step : FlipAhead - step;
            var i = ((index + distance * direction) % files.Count + files.Count) % files.Count;
            if (seen.Add(i) && Native.KindOf(files[i]) != Kind.Video) wanted.Add(files[i]);
        }
        loader.ReadAhead(wanted);
    }

    private void FillThumbnail(ContainerContentChangingEventArgs e)
    {
        if (e.InRecycleQueue) return;
        var cell = (Grid)e.ItemContainer.ContentTemplateRoot;
        var file = (string)e.Item;
        ToolTipService.SetToolTip(cell, Path.GetFileName(file));
        _ = LoadThumbnail((Image)cell.Children[1], file);
    }

    private async Task LoadThumbnail(Image image, string file)
    {
        image.Tag = file;
        var stamp = Stamp(file);
        if (thumbnails.TryGetValue(file, out var known))
        {
            image.Source = known.Image;
            if (known.Stamp == stamp) return;
        }
        else image.Source = null;
        await thumbnailSlots.WaitAsync();
        try
        {
            // The cell may have been reused while this waited its turn.
            if (!Equals(image.Tag, file)) return;
            ImageSource? source = null;
            var small = Native.KindOf(file) == Kind.Video ? null : await loader.ThumbnailAsync(file, 192);
            if (small != null)
            {
                var target = new WriteableBitmap(small.Width, small.Height);
                small.Frames[0].Pixels.CopyTo(target.PixelBuffer);
                source = target;
            }
            else
            {
                // Explorer's thumbnails cover videos and formats the core lacks.
                var storage = await StorageFile.GetFileFromPathAsync(file);
                using var stream = await storage.GetThumbnailAsync(ThumbnailMode.SingleItem, 192);
                // An app's icon says less than the placeholder does.
                if (stream != null && stream.Type != ThumbnailType.Icon)
                {
                    var target = new BitmapImage();
                    await target.SetSourceAsync(stream);
                    source = target;
                }
            }
            if (source == null) return;
            if (thumbnails.Count > 600) thumbnails.Clear();
            thumbnails[file] = (source, stamp);
            if (Equals(image.Tag, file)) image.Source = source;
        }
        catch (Exception)
        {
            // A file that cannot be thumbnailed keeps the placeholder icon.
        }
        finally { thumbnailSlots.Release(); }
    }

    private void ToggleStrip()
    {
        settings.Thumbnails = !settings.Thumbnails;
        ApplyLayout();
    }

    private void ToggleDetails()
    {
        settings.Details = !settings.Details;
        ApplyLayout();
        ShowDetails();
    }

    private async void ShowDetails()
    {
        if (Details.Visibility != Visibility.Visible || CurrentFile is not { } file) return;
        var wanted = generation;
        var rows = await Task.Run(() => Native.Info(file));
        if (wanted != generation) return;
        DetailRows.Children.Clear();
        foreach (var (label, value) in rows)
        {
            DetailRows.Children.Add(new TextBlock
            {
                Text = label,
                Opacity = 0.6,
                Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
            });
            DetailRows.Children.Add(new TextBlock
            {
                Text = value,
                TextWrapping = TextWrapping.Wrap,
                IsTextSelectionEnabled = true,
                Margin = new Thickness(0, 0, 0, 10),
            });
        }
    }

    private void Prefetch()
    {
        var wanted = new List<string>();
        // Nearest first: the next one, the one just left, then further ahead.
        foreach (var distance in files.Count > 1 ? new[] { 1, -1, 2, 3 } : Array.Empty<int>())
        {
            var i = ((index + distance * direction) % files.Count + files.Count) % files.Count;
            if (i != index && Native.KindOf(files[i]) != Kind.Video && !wanted.Contains(files[i]))
                wanted.Add(files[i]);
        }
        loader.Prefetch(wanted);
    }

    /// <summary>Copies the current frame, turned as asked, to the screen.</summary>
    private void Draw()
    {
        if (picture == null) return;
        var pixels = picture.Frames[frame].Pixels;
        var (width, height) = turns % 2 == 1
            ? (picture.Height, picture.Width)
            : (picture.Width, picture.Height);
        if (turns != 0) pixels = Turn(pixels, picture.Width, picture.Height, turns);
        if (bitmap == null || bitmap.PixelWidth != width || bitmap.PixelHeight != height)
            bitmap = new WriteableBitmap(width, height);
        pixels.CopyTo(bitmap.PixelBuffer);
        bitmap.Invalidate();
        Photo.Source = bitmap;
    }

    private static byte[] Turn(byte[] source, int width, int height, int turns)
    {
        var target = GC.AllocateUninitializedArray<byte>(source.Length);
        var from = System.Runtime.InteropServices.MemoryMarshal.Cast<byte, uint>(source);
        var to = System.Runtime.InteropServices.MemoryMarshal.Cast<byte, uint>(target.AsSpan());
        for (var y = 0; y < height; y++)
            for (var x = 0; x < width; x++)
            {
                var at = turns switch
                {
                    1 => x * height + (height - 1 - y),
                    2 => (height - 1 - y) * width + (width - 1 - x),
                    _ => (width - 1 - x) * height + y,
                };
                to[at] = from[y * width + x];
            }
        return target;
    }

    private void NextFrame()
    {
        if (picture == null) return;
        frame = (frame + 1) % picture.Frames.Count;
        timer.Interval = TimeSpan.FromMilliseconds(picture.Frames[frame].DelayMs);
        Draw();
    }

    private void Rotate(int by)
    {
        if (picture == null) return;
        turns = (turns + by) % 4;
        Draw();
        Fit();
    }

    /// <summary>Screen pixels per layout unit.</summary>
    private double Density => Root.XamlRoot?.RasterizationScale ?? 1;

    /// <summary>Sizes the picture to the window, which is zoom factor 1.</summary>
    private void Fit()
    {
        if (picture == null || bitmap == null) return;
        double width = Scroller.ActualWidth, height = Scroller.ActualHeight;
        if (width <= 0 || height <= 0)
        {
            // Not laid out yet: SizeChanged will call again.
            return;
        }
        // Small pictures stay at their real size.
        var scale = Math.Min(width / bitmap.PixelWidth, height / bitmap.PixelHeight);
        if (!isPreview) scale = Math.Min(scale, 1 / Density);
        Photo.Width = bitmap.PixelWidth * scale;
        Photo.Height = bitmap.PixelHeight * scale;
        Surface.Width = width;
        Surface.Height = height;
        Scroller.MaxZoomFactor = (float)Math.Max(10, 32 / Density / scale);
        Scroller.ChangeView(0, 0, 1, true);
        UpdateTitle();
    }

    private void ActualSize()
    {
        if (bitmap == null || Photo.Width <= 0) return;
        ZoomTo((float)(bitmap.PixelWidth / Density / Photo.Width), null);
    }

    private void ZoomTo(float zoom, Windows.Foundation.Point? at)
    {
        zoom = Math.Clamp(zoom, Scroller.MinZoomFactor, Scroller.MaxZoomFactor);
        var anchor = at ?? new Windows.Foundation.Point(Scroller.ActualWidth / 2, Scroller.ActualHeight / 2);
        var ratio = zoom / Scroller.ZoomFactor;
        Scroller.ChangeView(
            (Scroller.HorizontalOffset + anchor.X) * ratio - anchor.X,
            (Scroller.VerticalOffset + anchor.Y) * ratio - anchor.Y, zoom, true);
    }

    private void ToggleFullScreen()
    {
        var full = AppWindow.Presenter.Kind != AppWindowPresenterKind.FullScreen;
        AppWindow.SetPresenter(full ? AppWindowPresenterKind.FullScreen : AppWindowPresenterKind.Default);
        revealed = false;
        if (!full) StopSlideshow();
        ApplyLayout();
    }

    private async void ChooseFile()
    {
        var picker = new FileOpenPicker { SuggestedStartLocation = PickerLocationId.PicturesLibrary };
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Handle);
        if (await picker.PickSingleFileAsync() is { } file) Open(file.Path);
    }

    private void Trash()
    {
        if (CurrentFile is not { } file) return;
        player.Source = null;
        if (!Shell.Recycle(Handle, file)) return;
        var inGrid = InGrid;
        files.RemoveAt(index);
        SetFiles();
        index = Math.Min(index, files.Count - 1);
        Show();
        if (inGrid) EnterGrid();
    }

    private async void Copy()
    {
        if (CurrentFile is not { } file) return;
        var package = new DataPackage { RequestedOperation = DataPackageOperation.Copy };
        package.SetStorageItems(new[] { await StorageFile.GetFileFromPathAsync(file) });
        Clipboard.SetContent(package);
    }
}
