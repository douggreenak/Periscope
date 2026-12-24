using System.Diagnostics;
using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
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
    private readonly SemaphoreSlim thumbnailSlots = new(2);
    private readonly Dictionary<string, ImageSource> thumbnails = new();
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
        Wire();
        ShowMessage("Press Ctrl+O, or drop a picture, video or folder here.");
        Root.Loaded += (_, _) =>
        {
            Root.Focus(FocusState.Programmatic);
            if (path != null) Open(path);
        };
    }

    private IntPtr Handle => WinRT.Interop.WindowNative.GetWindowHandle(this);

    private string? CurrentFile => index >= 0 && index < files.Count ? files[index] : null;

    private void Wire()
    {
        OpenButton.Click += (_, _) => ChooseFile();
        PreviousButton.Click += (_, _) => Go(index - 1);
        NextButton.Click += (_, _) => Go(index + 1);
        StripButton.Click += (_, _) => ToggleStrip();
        DetailsButton.Click += (_, _) => ToggleDetails();
        Strip.ItemClick += (_, e) => Go(files.IndexOf((string)e.ClickedItem));
        Strip.ContainerContentChanging += (sender, e) =>
        {
            if (e.InRecycleQueue) return;
            var image = (Image)((Grid)e.ItemContainer.ContentTemplateRoot).Children[1];
            _ = LoadThumbnail(image, (string)e.Item);
        };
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
        var handled = true;
        if (Down(VirtualKey.Control))
        {
            if (e.Key == VirtualKey.O) ChooseFile();
            else if (e.Key == VirtualKey.C) Copy();
            else if (e.Key == VirtualKey.W) Close();
            else handled = false;
        }
        else switch (e.Key)
        {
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
            case VirtualKey.Escape when AppWindow.Presenter.Kind == AppWindowPresenterKind.FullScreen:
                ToggleFullScreen(); break;
            case VirtualKey.Delete: Trash(); break;
            case VirtualKey.T: ToggleStrip(); break;
            case VirtualKey.I: ToggleDetails(); break;
            default: handled = false; break;
        }
        e.Handled = handled;
    }

    private void Open(string path)
    {
        if (Native.OpenFolder(path) is not { } folder)
        {
            ShowMessage($"Cannot open {Path.GetFileName(path)}.");
            return;
        }
        files.Clear();
        files.AddRange(folder.Files);
        index = folder.Index;
        Strip.ItemsSource = files.ToList();
        Show();
    }

    private void Go(int target)
    {
        if (files.Count == 0) return;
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

    private async void Show()
    {
        var wanted = ++generation;
        timer.Stop();
        player.Pause();
        player.Source = null;

        if (CurrentFile is not { } file)
        {
            Title = TitleText.Text = "Periscope";
            CountText.Text = "";
            DetailRows.Children.Clear();
            ShowMessage("No pictures left in this folder.");
            return;
        }
        var name = Path.GetFileName(file);
        TitleText.Text = name;
        Title = $"{name} - Periscope";
        CountText.Text = $"{index + 1} of {files.Count}";
        Prefetch();
        Strip.SelectedIndex = index;
        Strip.ScrollIntoView(file, ScrollIntoViewAlignment.Default);
        // Once the row is laid out, bring the current thumbnail to the middle.
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            (Strip.ContainerFromIndex(index) as ListViewItem)?.StartBringIntoView(
                new BringIntoViewOptions { HorizontalAlignmentRatio = 0.5, AnimationDesired = false }));
        ShowDetails();

        if (Native.KindOf(file) == Kind.Video)
        {
            picture = null;
            Photo.Source = null;
            player.Source = MediaSource.CreateFromUri(new Uri(file));
            ShowOnly(Player);
            return;
        }

        if (!loader.IsCached(file)) ShowPreview(file, wanted);

        try
        {
            var loaded = await loader.LoadAsync(file);
            if (wanted != generation) return;
            sharp = wanted;
            isPreview = false;
            picture = loaded;
            frame = 0;
            turns = 0;
            ShowOnly(Scroller);
            Draw();
            Fit();
            if (Environment.GetEnvironmentVariable("PERISCOPE_TIMING") != null)
            {
                var ms = (DateTime.Now - Process.GetCurrentProcess().StartTime).TotalMilliseconds;
                File.AppendAllText(Path.Combine(Path.GetTempPath(), "periscope-timing.log"),
                    $"picture ready {ms:F0} ms after start{Environment.NewLine}");
            }
            if (loaded.Frames.Count > 1)
            {
                timer.Interval = TimeSpan.FromMilliseconds(loaded.Frames[0].DelayMs);
                timer.Start();
            }
        }
        catch (Exception e)
        {
            if (wanted != generation) return;
            picture = null;
            ShowMessage(e is InvalidDataException ? e.Message : "This file could not be shown.");
        }
    }

    private async void ShowPreview(string file, int wanted)
    {
        var preview = await loader.PreviewAsync(file);
        if (preview == null || wanted != generation || sharp == wanted) return;
        isPreview = true;
        picture = preview;
        frame = 0;
        turns = 0;
        ShowOnly(Scroller);
        Draw();
        Fit();
    }

    private async Task LoadThumbnail(Image image, string file)
    {
        image.Tag = file;
        if (thumbnails.TryGetValue(file, out var known))
        {
            image.Source = known;
            return;
        }
        image.Source = null;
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
                if (stream != null)
                {
                    var target = new BitmapImage();
                    await target.SetSourceAsync(stream);
                    source = target;
                }
            }
            if (source == null) return;
            if (thumbnails.Count > 600) thumbnails.Clear();
            thumbnails[file] = source;
            if (Equals(image.Tag, file)) image.Source = source;
        }
        catch (Exception)
        {
            // A file that cannot be thumbnailed keeps the placeholder icon.
        }
        finally { thumbnailSlots.Release(); }
    }

    private void ToggleStrip() =>
        Strip.Visibility = Strip.Visibility == Visibility.Visible ? Visibility.Collapsed : Visibility.Visible;

    private void ToggleDetails()
    {
        var show = Details.Visibility != Visibility.Visible;
        Details.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        // The panel sits beside the picture, not over it.
        Stage.Margin = new Thickness(0, 0, show ? Details.Width : 0, 0);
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
        if (full) Strip.Visibility = Visibility.Collapsed;
        else Strip.Visibility = Visibility.Visible;
        TitleBar.Visibility = Bar.Visibility = full ? Visibility.Collapsed : Visibility.Visible;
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
        files.RemoveAt(index);
        Strip.ItemsSource = files.ToList();
        index = Math.Min(index, files.Count - 1);
        Show();
    }

    private async void Copy()
    {
        if (CurrentFile is not { } file) return;
        var package = new DataPackage { RequestedOperation = DataPackageOperation.Copy };
        package.SetStorageItems(new[] { await StorageFile.GetFileFromPathAsync(file) });
        Clipboard.SetContent(package);
    }
}
