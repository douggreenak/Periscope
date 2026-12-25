using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Storage.Pickers;

namespace Periscope;

/// <summary>Asks how to export a file, does it in the background, and shows how far it is.</summary>
public sealed partial class MainWindow
{
    private async void Export()
    {
        if (CurrentFile is not { } file) return;
        var targets = await Task.Run(() => Native.ExportTargets(file));
        if (CurrentFile != file) return;
        if (targets.Count == 0)
        {
            await Tell("This file cannot be exported", "It may be missing or empty.");
            return;
        }

        var here = Path.GetDirectoryName(file)!;
        var other = settings.ExportFolder;
        if (!Directory.Exists(other) || string.Equals(other, here, StringComparison.OrdinalIgnoreCase))
            other = "";

        var formats = new ListView { SelectionMode = ListViewSelectionMode.Single, MaxHeight = 260 };
        foreach (var target in targets)
        {
            var row = new Grid { ColumnSpacing = 12 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(new TextBlock { Text = target.Name });
            var ending = new TextBlock { Text = "." + target.Id, Opacity = 0.6 };
            Grid.SetColumn(ending, 1);
            row.Children.Add(ending);
            var item = new ListViewItem
            {
                Content = row,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            };
            AutomationProperties.SetName(item, $"{target.Name}, .{target.Id}");
            formats.Items.Add(item);
        }
        formats.SelectedIndex = Math.Max(0, targets.FindIndex(t => t.Id == settings.ExportFormat));

        var same = new RadioButton
        {
            Content = Place("The folder being viewed", here),
            GroupName = "export",
        };
        var elsewhere = new RadioButton { GroupName = "export" };
        void ShowOther() => elsewhere.Content = Place("Another folder", other == "" ? "None chosen yet" : other);
        ShowOther();
        var away = settings.ExportElsewhere && other != "";
        same.IsChecked = !away;
        elsewhere.IsChecked = away;
        var choose = new Button { Content = "Choose folder…" };
        var note = new TextBlock
        {
            TextWrapping = TextWrapping.Wrap,
            Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
            Opacity = 0.7,
        };

        var panel = new StackPanel { Spacing = 8, MinWidth = 400 };
        panel.Children.Add(new Border
        {
            Child = formats,
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(6),
            BorderBrush = (Brush)Application.Current.Resources["CardStrokeColorDefaultBrush"],
        });
        panel.Children.Add(new TextBlock
        {
            Text = "Save in",
            Margin = new Thickness(0, 8, 0, 0),
            Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"],
        });
        panel.Children.Add(same);
        panel.Children.Add(elsewhere);
        panel.Children.Add(choose);
        panel.Children.Add(note);
        var dialog = new ContentDialog
        {
            Title = $"Export {Path.GetFileName(file)}",
            Content = new ScrollViewer { Content = panel },
            PrimaryButtonText = "Export",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = Root.XamlRoot,
        };
        void Update()
        {
            var download = targets[Math.Max(formats.SelectedIndex, 0)].Download;
            note.Text = $"This needs FFmpeg, which Periscope downloads once: {(download + 999_999) / 1_000_000} MB.";
            note.Visibility = download > 0 ? Visibility.Visible : Visibility.Collapsed;
            dialog.PrimaryButtonText = download > 0 ? "Download and export" : "Export";
        }
        Update();
        formats.SelectionChanged += (_, _) => Update();
        formats.Loaded += (_, _) => formats.ScrollIntoView(formats.SelectedItem);
        async Task Choose()
        {
            var picker = new FolderPicker { SuggestedStartLocation = PickerLocationId.PicturesLibrary };
            picker.FileTypeFilter.Add("*");
            WinRT.Interop.InitializeWithWindow.Initialize(picker, Handle);
            if (await picker.PickSingleFolderAsync() is { } folder)
            {
                other = folder.Path;
                ShowOther();
                elsewhere.IsChecked = true;
            }
            else if (other == "") same.IsChecked = true;
        }
        choose.Click += async (_, _) => await Choose();
        // Picking "another" without having one leads straight to the chooser.
        elsewhere.Click += async (_, _) =>
        {
            if (other == "") await Choose();
        };

        if (await Ask(dialog) != ContentDialogResult.Primary) return;
        away = elsewhere.IsChecked == true && other != "";
        var format = targets[Math.Max(formats.SelectedIndex, 0)].Id;
        settings.ExportFormat = format;
        settings.ExportElsewhere = away;
        if (away) settings.ExportFolder = other;
        SaveSettings();
        Export(file, format, away ? other : here);
    }

    /// <summary>A choice of folder, with its path below it.</summary>
    private static StackPanel Place(string title, string path)
    {
        var panel = new StackPanel();
        panel.Children.Add(new TextBlock { Text = title });
        panel.Children.Add(new TextBlock
        {
            Text = path,
            Opacity = 0.6,
            MaxWidth = 380,
            HorizontalAlignment = HorizontalAlignment.Left,
            TextTrimming = TextTrimming.CharacterEllipsis,
            Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
        });
        return panel;
    }

    /// <summary>Browsing goes on meanwhile, and so may other exports.</summary>
    private async void Export(string file, string format, string folder)
    {
        var bar = new ProgressBar { Maximum = 1, Margin = new Thickness(0, 10, 0, 16) };
        // The arrow keys and space belong to the viewer.
        var button = new Button { Content = "Cancel", IsTabStop = false, AllowFocusOnInteraction = false };
        var row = new InfoBar
        {
            IsOpen = true,
            IsClosable = false,
            IsIconVisible = false,
            Title = $"Exporting to .{format}",
            Message = Path.GetFileName(file),
            Content = bar,
            ActionButton = button,
        };
        // Its own background lets the picture show through.
        var card = new Border
        {
            Child = row,
            CornerRadius = new CornerRadius(4),
            Background = (Brush)Application.Current.Resources["SolidBackgroundFillColorBaseBrush"],
        };
        Exports.Children.Add(card);

        var fraction = 0.0;
        var stop = false;
        RoutedEventHandler cancel = (_, _) =>
        {
            Volatile.Write(ref stop, true);
            button.IsEnabled = false;
        };
        button.Click += cancel;
        var ticker = DispatcherQueue.CreateTimer();
        ticker.Interval = TimeSpan.FromMilliseconds(150);
        ticker.Tick += (_, _) => bar.Value = Volatile.Read(ref fraction);
        ticker.Start();
        var (status, text) = await Task.Run(() => loader.Export(file, format, folder, done =>
        {
            Volatile.Write(ref fraction, done);
            return !Volatile.Read(ref stop);
        }));
        ticker.Stop();

        if (status != 0)
        {
            Exports.Children.Remove(card);
            if (text != "cancelled") await Tell("Could not export", text);
            return;
        }
        row.Title = "Saved";
        row.Message = Path.GetFileName(text);
        row.Severity = InfoBarSeverity.Success;
        row.IsIconVisible = true;
        row.Content = null;
        button.Content = "Show in Explorer";
        button.IsEnabled = true;
        button.Click -= cancel;
        button.Click += (_, _) =>
        {
            Shell.ShowInExplorer(text);
            Exports.Children.Remove(card);
        };
        await Task.Delay(TimeSpan.FromSeconds(8));
        Exports.Children.Remove(card);
    }

    /// <summary>Asks before closing on exports under way.</summary>
    private async void CloseAfterAsking()
    {
        var answer = await Ask(new ContentDialog
        {
            Title = "Stop exporting?",
            Content = "An export is not finished. Closing Periscope stops it.",
            PrimaryButtonText = "Stop and close",
            CloseButtonText = "Keep open",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = Root.XamlRoot,
        });
        if (answer != ContentDialogResult.Primary) return;
        await Task.Run(loader.StopExports);
        SaveSettings();
        Close();
    }
}
