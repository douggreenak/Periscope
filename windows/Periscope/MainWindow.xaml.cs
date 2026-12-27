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
    /// <summary>The model or PDF on screen, and how it is being looked at.</summary>
    private Scene? scene;
    private int page;
    private float yaw, pitch, zoom = 1;
    private bool drawing, redraw;

    public MainWindow(Loader loader, string? path)
    {
        this.loader = loader;
        InitializeComponent();
        SystemBackdrop = new MicaBackdrop();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleBar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Periscope.ico"));
        Player.SetMediaPlayer(player);
        player.MediaOpened += (_, _) => opened.TrySetResult();
        player.MediaFailed += (_, error) => DispatcherQueue.TryEnqueue(() =>
        {
            // It may be about a file already left.
            if (playing != generation || InGrid) return;
            playing = -1;
            // MF_E_NO_AUDIO_PLAYBACK_DEVICE: nothing to do with the file.
            if (error.ExtendedErrorCode?.HResult == unchecked((int)0xC00D36FA))
                ShowTrouble("This computer has no speakers or headphones to play sound on.");
            else ShowUnplayable();
        });
        timer.Tick += (_, _) => NextFrame();
        settle.Tick += (_, _) => Settled();
        slideshow.Tick += (_, _) =>
        {
            // A video plays to its end before the show moves on.
            var playing = player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing;
            if (converting == null && (Player.Visibility != Visibility.Visible || !playing)) Go(index + 1);
        };
        rescan.Tick += (_, _) =>
        {
            rescan.Stop();
            Refresh();
        };
        Wire();
        WireFiles();
        ApplyHidden();
        RestoreWindow();
        WireUpdates();
        TitleIcon.Source = Icon;
        ShowWelcome();
        Root.Loaded += (_, _) =>
        {
            Root.Focus(FocusState.Programmatic);
            if (path != null) Open(path);
            CheckForUpdatesSoon();
            KeepMenu();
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
        MediaOnlyButton.IsChecked = settings.MediaOnly;
        ApplyLayout();
        AppWindow.Closing += (_, e) =>
        {
            SaveSettings();
            if (editor?.Unsaved == true)
            {
                e.Cancel = true;
                editor.Leave(Close);
                return;
            }
            if (loader.Exporting == 0) return;
            e.Cancel = true;
            CloseAfterAsking();
        };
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
        // Black surrounds pictures and video; text and the grid keep their colours.
        Scroller.Background = full ? new SolidColorBrush(Microsoft.UI.Colors.Black) : null;
        Grid.SetRow(Strip, full ? 2 : 3);
        Strip.VerticalAlignment = VerticalAlignment.Bottom;
        Strip.Background = full
            ? (Brush)Application.Current.Resources["SolidBackgroundFillColorBaseBrush"]
            : null;
        Strip.Visibility = settings.Thumbnails && !InGrid && (!full || revealed)
            ? Visibility.Visible : Visibility.Collapsed;
        StripButton.IsChecked = settings.Thumbnails;
        DetailsButton.IsChecked = settings.Details;
        var details = settings.Details && !slideshow.IsEnabled && !InGrid && CurrentFile != null;
        Details.Visibility = details ? Visibility.Visible : Visibility.Collapsed;
        // The panel sits beside the picture, not over it.
        Stage.Margin = new Thickness(0, 0, details ? Details.Width : 0, 0);
    }

    /// <summary>The pointer is near the bottom in full screen.</summary>
    private bool revealed;

    private void Wire()
    {
        FullButton.Click += (_, _) => ToggleFullScreen();
        UpButton.Click += (_, _) => GoUp();
        PageBackButton.Click += (_, _) => TurnPage(-1);
        PageForwardButton.Click += (_, _) => TurnPage(1);
        MediaOnlyButton.Click += (_, _) =>
        {
            settings.MediaOnly = MediaOnlyButton.IsChecked == true;
            SaveSettings();
            Refresh();
        };
        // Also the moves that the text view keeps to itself.
        Root.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler((_, e) =>
        {
            if (!IsFullScreen) return;
            var near = e.GetCurrentPoint(Root).Position.Y > Root.ActualHeight - 110;
            if (near == revealed) return;
            revealed = near;
            ApplyLayout();
            // It was not laid out while hidden.
            if (near && CurrentFile is { } file) Strip.ScrollIntoView(file);
        }), handledEventsToo: true);
        OpenButton.Click += (_, _) => ChooseFile();
        PreviousButton.Click += (_, _) => Go(index - 1);
        NextButton.Click += (_, _) => Go(index + 1);
        GridButton.Click += (_, _) => ToggleGrid();
        SlideshowButton.Click += (_, _) => ToggleSlideshow();
        SourceButton.Click += (_, _) => ToggleSource();
        EditButton.Click += (_, _) => Edit();
        // A document keeps to a readable width in a wide window.
        PageView.SizeChanged += (_, e) =>
        {
            var side = Math.Max(24, (e.NewSize.Width - 760) / 2);
            PageView.Padding = new Thickness(side, 24, side, 24);
        };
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
                ChooseInGrid();
        };
        Tiles.ContainerContentChanging += (_, e) => FillThumbnail(e);
        Scroller.ViewChanged += (_, _) => UpdateTitle();
        StripButton.Click += (_, _) => ToggleStrip();
        DetailsButton.Click += (_, _) => ToggleDetails();
        Strip.ItemClick += (_, e) => Go(files.IndexOf((string)e.ClickedItem));
        Strip.ContainerContentChanging += (_, e) => FillThumbnail(e);
        RotateButton.Click += (_, _) => Rotate(1);
        DeleteButton.Click += (_, _) => Trash();
        Bar.Closed += (_, _) => { if (!asking) Root.Focus(FocusState.Programmatic); };
        FitButton.Click += (_, _) => Fit();
        ActualButton.Click += (_, _) => ActualSize();
        ZoomInButton.Click += (_, _) => ZoomBy(1.25f);
        ZoomOutButton.Click += (_, _) => ZoomBy(0.8f);
        ExportButton.Click += (_, _) => Export();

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
            e.Handled = true;
            if (IsModel)
            {
                ZoomModel(factor);
                return;
            }
            ZoomTo(Scroller.ZoomFactor * factor, point.Position);
            e.Handled = true;
        };
        Surface.PointerPressed += (_, e) =>
        {
            // A finger pans a picture by itself, but must be followed to turn a model.
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse && !IsModel) return;
            dragFrom = e.GetCurrentPoint(Scroller).Position;
            Surface.CapturePointer(e.Pointer);
        };
        Surface.PointerMoved += (_, e) =>
        {
            if (dragFrom is not { } from) return;
            var to = e.GetCurrentPoint(Scroller).Position;
            if (IsModel)
            {
                yaw += (float)(to.X - from.X) * 0.01f;
                pitch = Math.Clamp(pitch + (float)(to.Y - from.Y) * 0.01f, -1.57f, 1.57f);
                dragFrom = to;
                DrawModel();
                return;
            }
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
        // The editor has its own keys, and none of the viewer's act behind it.
        if (editor != null) return;
        if (Bar.IsOpen)
        {
            // The menu moves and chooses for itself; any other key puts it away.
            if (e.Key is VirtualKey.Up or VirtualKey.Down or VirtualKey.Left or VirtualKey.Right or VirtualKey.Home
                or VirtualKey.End or VirtualKey.Tab or VirtualKey.Enter or VirtualKey.Space
                or VirtualKey.Control or VirtualKey.Shift or VirtualKey.Menu)
                return;
            Bar.IsOpen = false;
            if (e.Key == VirtualKey.Escape)
            {
                e.Handled = true;
                return;
            }
        }
        // A dialog's keys pass through here too: typing in one is not a command.
        if (asking || InMenu(e)) return;
        var handled = true;
        var video = Player.Visibility == Visibility.Visible;
        if (FileKey(e))
        {
            repeating = false;
            e.Handled = true;
            return;
        }
        if (SheetKey(e.Key))
        {
            e.Handled = true;
            return;
        }
        // Text scrolls and copies for itself.
        if (Reading &&
            (e.Key is VirtualKey.Up or VirtualKey.Down or VirtualKey.PageUp or VirtualKey.PageDown
                or VirtualKey.Home or VirtualKey.End ||
             e.Key is VirtualKey.A or VirtualKey.C && Down(VirtualKey.Control)))
            return;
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
                case VirtualKey.Enter: ChooseInGrid(); break;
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
            if (e.Key == VirtualKey.O && Down(VirtualKey.Shift)) ChooseFolder();
            else if (e.Key == VirtualKey.O) ChooseFile();
            else if (e.Key == VirtualKey.U) ToggleSource();
            else if (e.Key == VirtualKey.E && Down(VirtualKey.Shift)) Edit();
            else if (e.Key == VirtualKey.E)
            {
                if (InGrid && Tiles.SelectedIndex >= 0) index = Tiles.SelectedIndex;
                Export();
            }
            else if (e.Key == VirtualKey.W)
            {
                // Closing from code does not raise the event that saves.
                SaveSettings();
                if (loader.Exporting == 0) Close();
                else CloseAfterAsking();
            }
            else handled = false;
        }
        else switch (e.Key)
        {
            case VirtualKey.PageUp or VirtualKey.Up when scene?.Pages > 1: TurnPage(-1); break;
            case VirtualKey.PageDown or VirtualKey.Down when scene?.Pages > 1: TurnPage(1); break;
            case VirtualKey.Enter: EnterFolder(); break;
            case VirtualKey.Left when video && Down(VirtualKey.Shift): Seek(-5); break;
            case VirtualKey.Right when video && Down(VirtualKey.Shift): Seek(5); break;
            case VirtualKey.G: ToggleGrid(); break;
            case VirtualKey.S: ToggleSlideshow(); break;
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
            case VirtualKey.Add or (VirtualKey)187: ZoomBy(1.25f); break;
            case VirtualKey.Subtract or (VirtualKey)189: ZoomBy(0.8f); break;
            case VirtualKey.Number0 or VirtualKey.NumberPad0:
                if (IsModel)
                {
                    ResetModel();
                    DrawModel();
                }
                else Fit();
                break;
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

    private void ShowPath(string path)
    {
        StopSlideshow();
        if (Native.OpenFolder(path, settings.Sort, settings.Descending, settings.MediaOnly) is not { } folder)
        {
            var name = Path.GetFileName(path.TrimEnd('\\'));
            var why = Shell.Exists(path) ? "Windows would not let Periscope read it." : "It is not there any more.";
            // What is on screen stays there.
            if (CurrentFile != null) _ = Tell($"Cannot open {name}", why);
            else ShowCard(null, "\uE7BA", $"Cannot open {name}", why, ("Open another…", ChooseFile));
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
                NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName | NotifyFilters.LastWrite |
                    NotifyFilters.Size,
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
            Native.OpenFolder(directory, settings.Sort, settings.Descending, settings.MediaOnly) is not { } folder)
            return;
        var before = CurrentFile;
        var wanted = keep ?? before;
        var found = folder.Files.FindIndex(f => string.Equals(f, wanted, StringComparison.OrdinalIgnoreCase));
        var changed = !files.SequenceEqual(folder.Files);
        // Files come into an empty folder as they would show on opening it.
        var wasEmpty = files.Count == 0;
        var marked = InGrid && keep == null ? Tiles.SelectedItems.OfType<string>().ToHashSet() : new();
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
        var inGrid = InGrid || wasEmpty;
        var rewritten = CurrentFile is { } file && Stamp(file) != shownStamp;
        if (CurrentFile != before || (rewritten && !inGrid))
        {
            Show();
            if (inGrid) EnterGrid();
        }
        else
        {
            Strip.SelectedIndex = index;
            // Listing the same files again must not undo a longer highlight.
            if (changed || keep != null)
            {
                Tiles.SelectedIndex = index;
                if (inGrid)
                {
                    Tiles.ScrollIntoView(Tiles.SelectedItem);
                    FocusTile();
                }
            }
            UpdateTitle();
        }
        if (!changed || marked.Count < 2 || !InGrid) return;
        foreach (var kept in files.Where(marked.Contains))
            if (!Tiles.SelectedItems.Contains(kept)) Tiles.SelectedItems.Add(kept);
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
        if (!InGrid && Scroller.Visibility == Visibility.Visible && !isPreview && Native.KindOf(file) == Kind.Image &&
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
        StopPlaying();
        CloseScene();
        Stage.Visibility = Visibility.Collapsed;
        Tiles.Visibility = Visibility.Visible;
        ApplyLayout();
        Tiles.SelectedIndex = index;
        Tiles.ScrollIntoView(Tiles.SelectedItem);
        UpdateTitle();
        Enable();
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

    /// <summary>Shows the highlighted file, or goes into it if it is a folder.</summary>
    private void ChooseInGrid()
    {
        LeaveGrid(Tiles.SelectedIndex);
        EnterFolder();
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
        // A folder's dots are part of its name.
        var isFolder = Directory.Exists(file);
        var extension = isFolder ? "" : Path.GetExtension(file);
        var name = isFolder ? Path.GetFileName(file) : Path.GetFileNameWithoutExtension(file);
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
        await StopPlaying();
        await Work("Rename", Stack.New, done =>
        {
            // Refuses to replace another file.
            if (isFolder) Directory.Move(file, target);
            else File.Move(file, target);
            done.Add(new Moved(file, target));
        });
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

    /// <summary>Every key, in groups; the first two groups are the left column.</summary>
    private static readonly (string Title, (string What, string Keys)[] Keys)[] Shortcuts =
    {
        ("Looking around", new[]
        {
            ("Previous and next file", "← →"),
            ("First and last file", "Home, End"),
            ("All files as a grid", "G"),
            ("Open a folder", "Enter"),
            ("Folder above", "Alt+↑"),
            ("Back and forward", "Alt+←, Alt+→"),
            ("Open a file or a folder", "Ctrl+O, Ctrl+Shift+O"),
            ("Go to a folder by its path", "Ctrl+L"),
            ("Find by name, find next", "Ctrl+F, F3"),
        }),
        ("Video and sound", new[]
        {
            ("Play or pause", "Space"),
            ("Skip 5 seconds", "Shift+← →"),
            ("Mute, repeat", "M, L"),
        }),
        ("Viewing", new[]
        {
            ("Zoom", "+ −, mouse wheel"),
            ("Fit the window, actual size", "0, 1"),
            ("Rotate right and left", "R, Shift+R"),
            ("Full screen", "F"),
            ("Slideshow", "S"),
            ("Source of a document or sheet", "Ctrl+U"),
            ("Edit a document or sheet", "Ctrl+Shift+E"),
            ("Turn pages", "Page Up, Page Down"),
            ("Details, row of thumbnails", "I, T"),
        }),
        ("Files", new[]
        {
            ("Open in the default program", "Ctrl+Enter"),
            ("Export to another format", "Ctrl+E"),
            ("Cut, copy, paste", "Ctrl+X, C, V"),
            ("Copy the path", "Ctrl+Shift+C"),
            ("Rename, new folder", "F2, Ctrl+Shift+N"),
            ("Recycle Bin, delete for good", "Del, Shift+Del"),
            ("Undo, redo", "Ctrl+Z, Ctrl+Y"),
            ("Properties", "Alt+Enter"),
            ("List again, settings", "F5, Ctrl+,"),
        }),
    };

    private async void ShowShortcuts()
    {
        var columns = new Grid { ColumnSpacing = 40 };
        for (var c = 0; c < 2; c++)
        {
            columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(350) });
            var column = new StackPanel { Spacing = 6 };
            Grid.SetColumn(column, c);
            columns.Children.Add(column);
            foreach (var (title, keys) in Shortcuts.Skip(c * 2).Take(2))
            {
                column.Children.Add(new TextBlock
                {
                    Text = title,
                    Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"],
                    Margin = new Thickness(0, column.Children.Count > 0 ? 14 : 0, 0, 2),
                });
                foreach (var (what, key) in keys)
                {
                    var row = new Grid();
                    row.Children.Add(new TextBlock { Text = what });
                    row.Children.Add(new TextBlock
                    {
                        Text = key,
                        Opacity = 0.6,
                        HorizontalAlignment = HorizontalAlignment.Right,
                    });
                    column.Children.Add(row);
                }
            }
        }
        var dialog = new ContentDialog
        {
            Title = "Keyboard shortcuts",
            Content = new ScrollViewer { Content = columns, Padding = new Thickness(0, 0, 16, 0) },
            CloseButtonText = "Close",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = Root.XamlRoot,
        };
        // Room for both columns.
        dialog.Resources["ContentDialogMaxWidth"] = 900.0;
        await Ask(dialog);
    }

    private async void ShowAbout()
    {
        var panel = new StackPanel { Spacing = 8, MinWidth = 320 };
        panel.Children.Add(new Image
        {
            Source = Icon, Width = 96, Height = 96, HorizontalAlignment = HorizontalAlignment.Left,
        });
        panel.Children.Add(new TextBlock
        {
            Text = "Periscope", Style = (Style)Application.Current.Resources["SubtitleTextBlockStyle"],
        });
        panel.Children.Add(new TextBlock { Text = $"Version {Version}", Opacity = 0.6 });
        panel.Children.Add(new TextBlock
        {
            Text = "A fast viewer for every kind of file. Free software under the GNU GPL, version 3.",
            TextWrapping = TextWrapping.Wrap,
        });
        panel.Children.Add(new HyperlinkButton
        {
            Content = "Website, help and source code",
            NavigateUri = new Uri("https://github.com/douggreenak/Periscope"),
            Padding = new Thickness(0),
        });
        await Ask(new ContentDialog
        {
            Content = panel,
            CloseButtonText = "Close",
            DefaultButton = ContentDialogButton.Close,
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

    private EditorPanel? editor;

    /// <summary>
    /// Opens the editor over the viewer. A clear step of its own, so that no
    /// stray key can change a file.
    /// </summary>
    private async void Edit()
    {
        if (editor != null || asking || InGrid || CurrentFile is not { } file || !EditFile.Editable(file)) return;
        if (slideshow.IsEnabled) ToggleSlideshow();
        var (opened, why) = EditFile.Open(file);
        if (opened == null)
        {
            await Tell("Cannot edit this file", why);
            return;
        }
        var panel = new EditorPanel(opened, file, Ask, () => Root.XamlRoot);
        if (panel.Refused is { } refused)
        {
            await Tell("Cannot edit this file", refused);
            return;
        }
        panel.Saved += Show;
        // Reading the file again behind must not take the keys away.
        panel.LosingFocus += (_, e) =>
        {
            for (var at = e.NewFocusedElement; at != null && at != panel; at = VisualTreeHelper.GetParent(at))
                if (at == Root)
                {
                    e.TryCancel();
                    return;
                }
        };
        panel.Closed += () =>
        {
            Root.Children.Remove(panel);
            editor = null;
            Root.Focus(FocusState.Programmatic);
        };
        Grid.SetRow(panel, 1);
        Grid.SetRowSpan(panel, Math.Max(1, Root.RowDefinitions.Count - 1));
        Canvas.SetZIndex(panel, 10);
        editor = panel;
        Root.Children.Add(panel);
    }

    private void ShowOnly(FrameworkElement element)
    {
        foreach (var candidate in new FrameworkElement[] { Scroller, Player, TextView, PageView, Sheet, Card })
            candidate.Visibility = candidate == element ? Visibility.Visible : Visibility.Collapsed;
        // Only the sheet on screen is held on to.
        if (element != Sheet) Sheet.Show(null);
        SoundName.Visibility = Visibility.Collapsed;
        Busy.IsActive = false;
        Enable();
    }

    private static readonly BitmapImage Icon = new(new Uri(Path.Combine(AppContext.BaseDirectory, "Periscope.png")));

    /// <summary>Buttons that would do nothing are greyed.</summary>
    private void Enable()
    {
        var some = CurrentFile != null;
        foreach (var button in new Control[]
            { PreviousButton, NextButton, GridButton, DefaultButton, ExportButton, DeleteButton, SlideshowButton })
            button.IsEnabled = some;
        RotateButton.IsEnabled = FitButton.IsEnabled = ActualButton.IsEnabled =
            ZoomInButton.IsEnabled = ZoomOutButton.IsEnabled =
            some && !InGrid && Scroller.Visibility == Visibility.Visible;
        UpButton.IsEnabled = directory != null && Path.GetDirectoryName(directory) != null;
        FindButton.IsEnabled = some;
    }

    /// <summary>
    /// Shows a page in place of a picture: an image or else a glyph, words, and
    /// buttons for what can be done, the likeliest first.
    /// </summary>
    private void ShowCard(ImageSource? image, string glyph, string title, string text = "",
        params (string Label, Action Act)[] choices)
    {
        CardImage.Source = image;
        CardImage.Visibility = image != null ? Visibility.Visible : Visibility.Collapsed;
        CardIcon.Glyph = glyph;
        CardIcon.Visibility = image == null ? Visibility.Visible : Visibility.Collapsed;
        CardName.Text = title;
        CardText.Text = text;
        CardText.Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        CardProgress.Visibility = Visibility.Collapsed;
        CardButtons.Children.Clear();
        foreach (var (label, act) in choices)
        {
            // The keys belong to the window.
            var button = new Button { Content = label, IsTabStop = false };
            if (CardButtons.Children.Count == 0)
                button.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
            button.Click += (_, _) => act();
            CardButtons.Children.Add(button);
        }
        CardButtons.Visibility = choices.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        ShowOnly(Card);
        // Neither text just left nor a button may keep the keyboard.
        Root.Focus(FocusState.Programmatic);
    }

    private void ShowWelcome() => ShowCard(Icon, "", "Open anything",
        "Photos, videos, documents, 3D models and almost any other file.\nChoose one, or drop it here. " +
        "The arrow keys then go through everything in its folder.",
        ("Open file…", ChooseFile), ("Open folder…", ChooseFolder));

    private void ShowEmpty()
    {
        if (settings.MediaOnly)
            ShowCard(null, "\uE91B", "No photos or videos here", "Other files in this folder are not listed.",
                ("Show all files", () =>
                {
                    MediaOnlyButton.IsChecked = settings.MediaOnly = false;
                    Refresh();
                }),
                ("Folder above", GoUp));
        else
            ShowCard(null, "\uE8B7", "Empty folder", "", ("Folder above", GoUp), ("Open folder…", ChooseFolder));
    }

    private void ShowTrouble(string why) =>
        ShowCard(null, "\uE7BA", "Cannot show this file", why, ("Open in default program", OpenDefault));

    /// <summary>Says that the window is busy, if this file is still not shown in a while.</summary>
    private async void WaitFor(int wanted)
    {
        await Task.Delay(400);
        if (wanted != generation || shown == wanted || InGrid) return;
        // Not the picture before, which may look like this one.
        picture = null;
        Photo.Source = null;
        ShowOnly(Scroller);
        Busy.IsActive = true;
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
        StopPlaying();
        CloseScene();
        HideGrid();
        shownStamp = CurrentFile is { } onScreen ? Stamp(onScreen) : "";
        EditButton.Visibility = CurrentFile is { } open && EditFile.Editable(open) ? Visibility.Visible : Visibility.Collapsed;
        // Nothing but the pictures coming up should compete with this one.
        loader.Prefetch(Array.Empty<string>());

        if (CurrentFile is not { } file)
        {
            TitleText.Text = directory == null ? "Periscope" : Path.GetFileName(directory);
            Title = "Periscope";
            CountText.Text = "";
            DetailRows.Children.Clear();
            ApplyLayout();
            ShowEmpty();
            return;
        }
        if (Details.Visibility != Visibility.Visible && settings.Details) ApplyLayout();
        UpdateTitle();
        ReadAhead();
        Strip.SelectedIndex = index;
        Strip.ScrollIntoView(file, ScrollIntoViewAlignment.Default);
        // Once the row is laid out, bring the current thumbnail to the middle.
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            (Strip.ContainerFromIndex(index) as ListViewItem)?.StartBringIntoView(
                new BringIntoViewOptions { HorizontalAlignmentRatio = 0.5, AnimationDesired = false }));

        var kind = Native.KindOf(file);
        if (kind != Kind.Image)
        {
            picture = null;
            Photo.Source = null;
            if (kind == Kind.Video) ShowOnly(Scroller);
            else
            {
                var name = Path.GetFileName(file);
                var icon = icons.GetValueOrDefault(IconKey(file, kind));
                if (kind == Kind.Folder) ShowCard(icon, Glyph(kind), name, "", ("Open folder", EnterFolder));
                else ShowCard(icon, Glyph(kind), name);
            }
            shown = wanted;
        }
        else if (loader.QuickReady(file) is { } ready)
            ShowQuick(ready.Picture, ready.Complete, wanted);
        else
        {
            WaitFor(wanted);
            MakeQuick(file, wanted);
        }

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
        // The first frame of an animation is at its real size already.
        isPreview = quick.Frames[0].DelayMs == 0;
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
        switch (Native.KindOf(file))
        {
            case Kind.Video or Kind.Audio:
                Play(file, generation);
                break;
            case Kind.Text:
                ShowText(file, generation);
                break;
            case Kind.Image:
                if (Native.ps_scene_is_for(file) != 0)
                    OpenScene(file, generation);
                else if (loader.QuickReady(file) is not { Complete: true })
                    LoadFull(generation);
                Prefetch();
                break;
        }
    }

    /// <summary>The generation whose file the player holds, or -1.</summary>
    private int playing = -1;
    private Task playerWork = Task.CompletedTask;
    private TaskCompletionSource opened = new();

    /// <summary>
    /// Changes what the player holds, in order, away from the window's thread:
    /// Windows can take seconds to let go of a file it is still opening.
    /// </summary>
    private Task SetSource(string? file, Func<bool> wanted) =>
        playerWork = playerWork.ContinueWith(_ =>
        {
            try
            {
                if (!wanted()) return;
                var old = player.Source as IDisposable;
                if (file == null && old == null) return;
                opened = new(TaskCreationOptions.RunContinuationsAsynchronously);
                player.Source = file == null ? null : MediaSource.CreateFromUri(new Uri(file));
                old?.Dispose();
            }
            // The window is closing, or the player has just failed.
            catch (Exception e) when (e is ObjectDisposedException or System.Runtime.InteropServices.COMException) { }
        }, TaskScheduler.Default);

    /// <summary>Finished once the file is let go of.</summary>
    private Task StopPlaying()
    {
        playing = -1;
        converting?.Cancel();
        converting = null;
        return SetSource(null, () => true);
    }

    /// <summary>Set while a copy of a video that can be played is being made.</summary>
    private CancellationTokenSource? converting;
    /// <summary>What the player holds is such a copy.</summary>
    private bool isCopy;

    /// <summary>Offers to convert what Windows cannot play, or does it if it can be done now.</summary>
    private void ShowUnplayable()
    {
        var failed = isCopy;
        StopPlaying();
        if (failed || CurrentFile is not { } file || Native.PlayableDownload() is not { } download)
            ShowTrouble("Windows cannot play this format.");
        else if (download == 0) ConvertToPlay();
        else
            ShowCard(icons.GetValueOrDefault(IconKey(file, Native.KindOf(file))), "\uE714",
                "Windows cannot play this by itself",
                $"Periscope can, with a converter that it downloads once ({(download + 999_999) / 1_000_000} MB).",
                ("Download and play", ConvertToPlay), ("Open in default program", OpenDefault));
    }

    /// <summary>Makes a copy of the video or sound that Windows can play, then plays it.</summary>
    private async void ConvertToPlay()
    {
        if (CurrentFile is not { } file) return;
        var wanted = generation;
        ShowCard(icons.GetValueOrDefault(IconKey(file, Native.KindOf(file))), "\uE714", "Getting this ready to play",
            "Windows cannot play it as it is, so Periscope is making a copy that it can. " +
            "The file itself stays as it was.", ("Open in default program", OpenDefault));
        CardProgress.Value = 0;
        CardProgress.Visibility = Visibility.Visible;
        var stop = converting = new CancellationTokenSource();
        var told = 0;
        var (status, text) = await Task.Run(() => Native.Playable(file, part =>
        {
            var now = (int)(part * 100);
            if (now != told)
            {
                told = now;
                DispatcherQueue.TryEnqueue(() =>
                {
                    if (converting == stop) CardProgress.Value = now;
                });
            }
            return !stop.IsCancellationRequested;
        }));
        if (converting != stop || wanted != generation || InGrid) return;
        converting = null;
        if (status == 0) Play(text, wanted, copy: true);
        else ShowTrouble(text);
    }

    /// <summary>Plays the current file, or a copy of it that Windows can play.</summary>
    private async void Play(string file, int wanted, bool copy = false)
    {
        playing = wanted;
        isCopy = copy;
        var patience = Task.Delay(300);
        await SetSource(file, () => wanted == generation);
        // Until then the controls would tell of the file before, or of its failure.
        var ready = Task.WhenAny(opened.Task, Task.Delay(8000));
        if (await Task.WhenAny(ready, patience) != ready && playing == wanted && !InGrid &&
            Player.Visibility != Visibility.Visible && Card.Visibility != Visibility.Visible)
            Busy.IsActive = true;
        await ready;
        // Left, or already found to be unplayable.
        if (playing != wanted || wanted != generation || InGrid) return;
        var kind = CurrentFile is { } current ? Native.KindOf(current) : Kind.Other;
        // Without this the window would only stay black.
        if (kind == Kind.Video && !copy && opened.Task.IsCompleted && player.PlaybackSession.NaturalVideoWidth == 0)
        {
            ShowUnplayable();
            return;
        }
        ShowOnly(Player);
        if (kind != Kind.Audio) return;
        SoundName.Text = Path.GetFileName(CurrentFile);
        SoundName.Visibility = Visibility.Visible;
    }

    private static string Glyph(Kind kind) => kind switch
    {
        Kind.Image => "\uE91B",
        Kind.Video => "\uE714",
        Kind.Audio => "\uE8D6",
        Kind.Folder => "\uE8B7",
        _ => "\uE8A5",
    };

    /// <summary>The file whose source is asked for in place of its set-out form.</summary>
    private string? source;

    private async void ShowText(string file, int wanted)
    {
        var plain = source == file;
        var dark = Root.ActualTheme == ElementTheme.Dark;
        var (table, rtf, text) = await Task.Run(() =>
        {
            var table = plain ? null : TableFile.Open(file);
            var rtf = plain || table != null ? "" : Native.DocumentRtf(file, dark);
            return (table, rtf, table == null && rtf.Length == 0 ? Native.Text(file) : "");
        });
        if (wanted != generation || InGrid)
        {
            table?.Dispose();
            return;
        }
        if (table != null)
        {
            ShowOnly(Sheet);
            Sheet.Show(table);
            Sheet.Focus(FocusState.Programmatic);
        }
        else if (rtf.Length > 0)
        {
            // On screen first: fonts set in a hidden box are not drawn.
            ShowOnly(PageView);
            PageView.UpdateLayout();
            PageView.IsReadOnly = false;
            PageView.Document.SetText(Microsoft.UI.Text.TextSetOptions.FormatRtf, rtf);
            PageView.IsReadOnly = true;
            PageView.Document.Selection.SetRange(0, 0);
            PageView.Focus(FocusState.Programmatic);
        }
        else
        {
            TextView.Text = text;
            ShowOnly(TextView);
            TextView.Focus(FocusState.Programmatic);
        }
    }

    /// <summary>Turns between a document set out and what is written in its file.</summary>
    private void ToggleSource()
    {
        if (InGrid || CurrentFile is not { } file || Native.KindOf(file) is not (Kind.Text or Kind.Other))
            return;
        source = source == file ? null : file;
        ShowText(file, generation);
    }

    /// <summary>Text or a document with words picked out, which Ctrl+C is for.</summary>
    private bool Reading => !InGrid &&
        (TextView.Visibility == Visibility.Visible || PageView.Visibility == Visibility.Visible);

    /// <summary>
    /// Keys that move about a sheet. Left and right still turn to other files,
    /// until a cell is picked.
    /// </summary>
    private bool SheetKey(VirtualKey key)
    {
        if (InGrid || Sheet.Visibility != Visibility.Visible) return false;
        var shift = Down(VirtualKey.Shift);
        var held = Sheet.HasPicked;
        if (Down(VirtualKey.Control))
        {
            if (key == VirtualKey.A) Sheet.SelectAll();
            else if (key == VirtualKey.C && held) Sheet.Copy();
            else return false;
            return true;
        }
        switch (key)
        {
            case VirtualKey.Escape when held: Sheet.Unpick(); break;
            case VirtualKey.Up when held || shift: Sheet.Move(-1, 0, shift); break;
            case VirtualKey.Down when held || shift: Sheet.Move(1, 0, shift); break;
            case VirtualKey.Left when held: Sheet.Move(0, -1, shift); break;
            case VirtualKey.Right when held: Sheet.Move(0, 1, shift); break;
            case VirtualKey.Up: Sheet.ScrollRows(-3); break;
            case VirtualKey.Down: Sheet.ScrollRows(3); break;
            case VirtualKey.PageUp: Sheet.ScrollPage(-1); break;
            case VirtualKey.PageDown: Sheet.ScrollPage(1); break;
            case VirtualKey.Home: Sheet.ScrollToEnd(false); break;
            case VirtualKey.End: Sheet.ScrollToEnd(true); break;
            default: return false;
        }
        return true;
    }

    private bool IsModel => scene is { Pages: 0 };

    private void CloseScene()
    {
        scene?.Dispose();
        scene = null;
        redraw = false;
        PagerBar.Visibility = Visibility.Collapsed;
    }

    /// <summary>Opens a model or PDF, so that it can be turned or paged through.</summary>
    private async void OpenScene(string file, int wanted)
    {
        // It draws the first view itself if the quick one failed.
        var opened = await Task.Run(() => Scene.Open(file));
        if (opened == null)
        {
            // The full load says what is wrong.
            if (wanted == generation && sharp != wanted) LoadFull(wanted);
            return;
        }
        if (wanted != generation || InGrid)
        {
            opened.Dispose();
            return;
        }
        scene = opened;
        page = 0;
        ResetModel();
        if (opened.Pages > 1)
        {
            PageText.Text = $"1 of {opened.Pages}";
            PagerBar.Visibility = Visibility.Visible;
        }
        if (opened.Pages == 0)
        {
            // A picture still on its way would undo the turning.
            sharp = wanted;
            DrawModel();
        }
    }

    private void ResetModel() => (yaw, pitch, zoom) = (0.6f, 0.5f, 1);

    private void ZoomModel(float by)
    {
        zoom = Math.Clamp(zoom * by, 0.05f, 50);
        DrawModel();
    }

    private void ZoomBy(float factor)
    {
        if (IsModel) ZoomModel(factor);
        else ZoomTo(Scroller.ZoomFactor * factor, null);
    }

    /// <summary>Draws the model as now viewed; changes made meanwhile are drawn next.</summary>
    private async void DrawModel()
    {
        if (scene is not { Pages: 0 } model) return;
        if (drawing)
        {
            redraw = true;
            return;
        }
        drawing = true;
        var wanted = generation;
        var width = (int)Math.Max(Stage.ActualWidth * Density, 640);
        var height = (int)Math.Max(Stage.ActualHeight * Density, 480);
        var (y, p, z) = (yaw, pitch, zoom);
        var drawn = await Task.Run(() => model.View(y, p, z, width, height));
        drawing = false;
        if (wanted == generation && !InGrid && drawn != null) ShowDrawn(drawn);
        if (redraw)
        {
            redraw = false;
            DrawModel();
        }
    }

    private void ShowDrawn(Picture drawn)
    {
        isPreview = true;
        picture = drawn;
        frame = 0;
        ShowOnly(Scroller);
        Draw();
        Fit();
    }

    private async void TurnPage(int by)
    {
        if (scene is not { Pages: > 1 } document) return;
        var target = Math.Clamp(page + by, 0, document.Pages - 1);
        if (target == page) return;
        page = target;
        PageText.Text = $"{target + 1} of {document.Pages}";
        var wanted = generation;
        var drawn = await Task.Run(() => document.Page(target));
        if (wanted == generation && page == target && drawn != null) ShowDrawn(drawn);
    }

    /// <summary>Goes into the current file, if it is a folder.</summary>
    private void EnterFolder()
    {
        if (CurrentFile is { } folder && Directory.Exists(folder)) Open(folder);
    }

    /// <summary>Opens the folder above, on the one just left.</summary>
    private void GoUp()
    {
        if (directory is not { } here || Path.GetDirectoryName(here) is not { } above) return;
        Open(above);
        var at = files.FindIndex(f => string.Equals(f, here, StringComparison.OrdinalIgnoreCase));
        if (at < 0) return;
        index = at;
        Strip.SelectedIndex = Tiles.SelectedIndex = at;
        Tiles.ScrollIntoView(files[at]);
        UpdateTitle();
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
            ShowTrouble(e is InvalidDataException ? e.Message : "Something went wrong while reading it.");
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
            if (seen.Add(i) && Native.KindOf(files[i]) == Kind.Image) wanted.Add(files[i]);
        }
        loader.ReadAhead(wanted);
    }

    private void FillThumbnail(ContainerContentChangingEventArgs e)
    {
        if (e.InRecycleQueue) return;
        var cell = (Grid)e.ItemContainer.ContentTemplateRoot;
        var file = (string)e.Item;
        ToolTipService.SetToolTip(cell, Path.GetFileName(file));
        var kind = Native.KindOf(file);
        ((FontIcon)cell.Children[0]).Glyph = Glyph(kind);
        var name = (TextBlock)cell.Children[2];
        name.Text = Path.GetFileName(file);
        // The row of thumbnails names only what a picture does not show.
        name.Visibility = e.ItemContainer is GridViewItem || kind != Kind.Image
            ? Visibility.Visible : Visibility.Collapsed;
        _ = LoadThumbnail((Image)cell.Children[1], file);
    }

    private async Task LoadThumbnail(Image image, string file)
    {
        image.Tag = file;
        var kind = Native.KindOf(file);
        // The icon would show through a picture with clear parts.
        void Put(ImageSource? source)
        {
            image.Source = source;
            ((Grid)image.Parent).Children[0].Visibility = source == null ? Visibility.Visible : Visibility.Collapsed;
        }
        if (kind is not (Kind.Image or Kind.Video))
        {
            var icon = icons.GetValueOrDefault(IconKey(file, kind));
            Put(icon);
            if (icon == null && await FileIcon(file, kind) is { } made && Equals(image.Tag, file)) Put(made);
            return;
        }
        void NameIt()
        {
            if (Equals(image.Tag, file)) ((Grid)image.Parent).Children[2].Visibility = Visibility.Visible;
        }
        var stamp = Stamp(file);
        if (thumbnails.TryGetValue(file, out var known))
        {
            Put(known.Image);
            if (known.Stamp == stamp) return;
        }
        else Put(null);
        await thumbnailSlots.WaitAsync();
        try
        {
            // The cell may have been reused while this waited its turn.
            if (!Equals(image.Tag, file)) return;
            ImageSource? source = null;
            var small = kind == Kind.Video ? null : await loader.ThumbnailAsync(file, 192);
            if (small != null)
            {
                var target = new WriteableBitmap(small.Width, small.Height);
                small.Frames[0].Pixels.CopyTo(target.PixelBuffer);
                source = target;
            }
            else
            {
                // Explorer's thumbnails cover videos and formats the core lacks.
                using var stream = await ShellPicture(file, kind, ThumbnailMode.SingleItem, 192).ConfigureAwait(Later);
                // An app's icon says less than the placeholder does.
                if (stream != null && stream.Type != ThumbnailType.Icon)
                {
                    var target = new BitmapImage();
                    await target.SetSourceAsync(stream);
                    source = target;
                }
                // Videos Windows has no codec for, if FFmpeg is here.
                else if (kind == Kind.Video && await loader.ThumbnailAsync(file, 192) is { } still)
                {
                    var target = new WriteableBitmap(still.Width, still.Height);
                    still.Frames[0].Pixels.CopyTo(target.PixelBuffer);
                    source = target;
                }
            }
            if (source == null)
            {
                NameIt();
                return;
            }
            if (thumbnails.Count > 600) thumbnails.Clear();
            thumbnails[file] = (source, stamp);
            if (Equals(image.Tag, file)) Put(source);
        }
        catch (Exception)
        {
            // A file that cannot be thumbnailed keeps the placeholder icon.
            NameIt();
        }
        finally { thumbnailSlots.Release(); }
    }

    /// <summary>Explorer's icons, one for each type of file.</summary>
    private readonly Dictionary<string, ImageSource> icons = new();

    private static string IconKey(string file, Kind kind) =>
        kind == Kind.Folder ? "folder" : Path.GetExtension(file).ToLowerInvariant();

    /// <summary>Back on this thread, but never at once: the lists ask while they are being laid out.</summary>
    private const ConfigureAwaitOptions Later =
        ConfigureAwaitOptions.ContinueOnCapturedContext | ConfigureAwaitOptions.ForceYielding;

    /// <summary>
    /// What Explorer shows for a file. Asking may let window messages in, and
    /// WinUI ends the program if one comes during layout, so another thread asks.
    /// </summary>
    private static Task<StorageItemThumbnail?> ShellPicture(string file, Kind kind, ThumbnailMode mode, uint size) =>
        Task.Run(async () =>
        {
            IStorageItemProperties item = kind == Kind.Folder
                ? await StorageFolder.GetFolderFromPathAsync(file)
                : await StorageFile.GetFileFromPathAsync(file);
            return (StorageItemThumbnail?)await item.GetThumbnailAsync(mode, size);
        });

    private async Task<ImageSource?> FileIcon(string file, Kind kind)
    {
        // Windows may say that an icon is not ready yet.
        for (var tries = 0; tries < 4; tries++)
        {
            try
            {
                using var stream = await ShellPicture(file, kind, ThumbnailMode.ListView, 96).ConfigureAwait(Later);
                if (stream == null) return null;
                var made = new BitmapImage();
                await made.SetSourceAsync(stream);
                icons[IconKey(file, kind)] = made;
                return made;
            }
            catch (System.Runtime.InteropServices.COMException) { await Task.Delay(200); }
            // The glyph stays.
            catch (Exception) { return null; }
        }
        return null;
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
        var rows = await Task.Run(() =>
        {
            var known = Native.Info(file);
            var more = new List<(string, string)>();
            if (Shell.TypeName(file) is { Length: > 0 } type) more.Add(("Kind", type));
            var changed = File.GetLastWriteTime(file);
            // The year 1601 stands for not known.
            if (changed.Year > 1601) more.Add(("Changed", changed.ToString("g")));
            if (Path.GetDirectoryName(file) is { } folder) more.Add(("Folder", folder));
            known.InsertRange(Math.Min(1, known.Count), more);
            return known;
        });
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
            if (i != index && Native.KindOf(files[i]) == Kind.Image && !wanted.Contains(files[i]))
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

    private async void ChooseFolder()
    {
        var picker = new FolderPicker { SuggestedStartLocation = PickerLocationId.PicturesLibrary };
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Handle);
        if (await picker.PickSingleFolderAsync() is { } folder) Open(folder.Path);
    }
}
