using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Periscope;

public sealed partial class MainWindow
{
    private async void ShowSettings()
    {
        if (asking) return;
        var panel = new StackPanel { Spacing = 4, Width = 460 };
        TextBlock Heading(string text) => new()
        {
            Text = text,
            Margin = new Thickness(0, 12, 0, 4),
            Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"],
        };
        void Switch(string text, bool on, Action<bool> set)
        {
            var toggle = new ToggleSwitch { Header = text, IsOn = on };
            toggle.Toggled += (_, _) =>
            {
                set(toggle.IsOn);
                SaveSettings();
            };
            panel.Children.Add(toggle);
        }

        Switch("Show hidden files", settings.ShowHidden, on =>
        {
            settings.ShowHidden = on;
            ApplyHidden();
            Refresh();
        });
        Switch("Photos and videos only", settings.MediaOnly, on =>
        {
            settings.MediaOnly = on;
            MediaOnlyButton.IsChecked = on;
            Refresh();
        });
        Switch("“Open in Periscope” when right-clicking in Explorer", DefaultApps.InMenu, on =>
        {
            settings.ExplorerMenu = on;
            Quietly(() => DefaultApps.InMenu = on);
        });
        Switch("Look for updates once a day", settings.AutoUpdate, on =>
        {
            settings.AutoUpdate = on;
            AutoUpdateButton.IsChecked = on;
        });

        panel.Children.Add(Heading("Default app"));
        panel.Children.Add(new TextBlock
        {
            Text = "Turn on a kind of file to open it in Periscope, or open it up for single types.",
            TextWrapping = TextWrapping.Wrap,
            Opacity = 0.7,
        });
        void OpenWindowsSettings()
        {
            Quietly(DefaultApps.Register);
            Shell.DefaultAppSettings();
        }
        var link = new HyperlinkButton { Content = "Choose in Windows Settings instead", Padding = new Thickness(0) };
        link.Click += (_, _) => OpenWindowsSettings();
        panel.Children.Add(link);
        // Its own message would not wrap.
        var heldText = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 380, Margin = new Thickness(0, 0, 0, 12) };
        var held = new InfoBar
        {
            Content = heldText,
            Severity = InfoBarSeverity.Informational,
            IsClosable = false,
            ActionButton = new Button { Content = "Open Windows Settings" },
        };
        ((Button)held.ActionButton).Click += (_, _) => OpenWindowsSettings();
        panel.Children.Add(held);

        // Held while switches are set to show how things are.
        var showing = false;
        var shows = new List<Action>();
        void ShowAll()
        {
            showing = true;
            foreach (var show in shows) show();
            showing = false;
        }
        void Change(string[] types, bool on)
        {
            var kept = new List<string>();
            Quietly(() =>
            {
                if (on) DefaultApps.Register();
                foreach (var type in types)
                    if (!DefaultApps.Set(type, on)) kept.Add(type);
                Shell.AssociationsChanged();
            });
            if (kept.Count > 0)
            {
                held.Title = "Windows needs you to confirm";
                heldText.Text = kept.Count == 1
                    ? $"Windows lets only you change the app for .{kept[0]}. Find it on Periscope's page in Windows Settings."
                    : $"Windows lets only you change the app for {kept.Count} of these types. " +
                      "Pick Periscope for them on its page in Windows Settings.";
                held.IsOpen = true;
                // The notice may be scrolled out of sight.
                held.StartBringIntoView();
            }
            ShowAll();
        }
        foreach (var (name, types) in DefaultApps.Groups)
        {
            var count = new TextBlock { Opacity = 0.6, VerticalAlignment = VerticalAlignment.Center };
            var whole = new ToggleSwitch { OnContent = "", OffContent = "", MinWidth = 0 };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(whole, name);
            var head = new Grid { ColumnSpacing = 12 };
            foreach (var width in new[] { new GridLength(1, GridUnitType.Star), GridLength.Auto, GridLength.Auto })
                head.ColumnDefinitions.Add(new ColumnDefinition { Width = width });
            var title = new TextBlock { Text = name, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(count, 1);
            Grid.SetColumn(whole, 2);
            head.Children.Add(title);
            head.Children.Add(count);
            head.Children.Add(whole);
            var expander = new Expander
            {
                Header = head,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            };
            whole.Toggled += (_, _) =>
            {
                if (!showing) Change(types, whole.IsOn);
            };
            shows.Add(() =>
            {
                var on = types.Count(t => DefaultApps.IsOurs("." + t));
                // On once it has every type it can take, so that turning it off
                // gives them back even when Windows holds on to some.
                whole.IsOn = on > 0 && types.All(t => DefaultApps.IsOurs("." + t) || DefaultApps.IsHeld(t));
                count.Text = on == 0 ? "" : $"{on} of {types.Length}";
            });
            // Hundreds of rows would be slow to make before they are wanted.
            expander.Expanding += (_, _) =>
            {
                if (expander.Content != null) return;
                var rows = new StackPanel();
                foreach (var type in types)
                {
                    var row = new Grid();
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(80) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    var app = new TextBlock
                    {
                        Opacity = 0.6,
                        VerticalAlignment = VerticalAlignment.Center,
                        TextTrimming = TextTrimming.CharacterEllipsis,
                    };
                    var toggle = new ToggleSwitch { OnContent = "", OffContent = "", MinWidth = 0 };
                    Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(toggle, "." + type);
                    Grid.SetColumn(app, 1);
                    Grid.SetColumn(toggle, 2);
                    row.Children.Add(new TextBlock { Text = "." + type, VerticalAlignment = VerticalAlignment.Center });
                    row.Children.Add(app);
                    row.Children.Add(toggle);
                    rows.Children.Add(row);
                    toggle.Toggled += (_, _) =>
                    {
                        if (!showing) Change(new[] { type }, toggle.IsOn);
                    };
                    shows.Add(() =>
                    {
                        toggle.IsOn = DefaultApps.IsOurs("." + type);
                        app.Text = Shell.ProgramName("." + type);
                    });
                }
                expander.Content = rows;
                ShowAll();
            };
            panel.Children.Add(expander);
        }
        ShowAll();
        // The user may come back from Windows Settings having changed some.
        void Returned(object sender, WindowActivatedEventArgs e)
        {
            if (e.WindowActivationState != WindowActivationState.Deactivated) ShowAll();
        }
        Activated += Returned;
        await Ask(new ContentDialog
        {
            Title = "Settings",
            Content = new ScrollViewer { Content = panel, Padding = new Thickness(0, 0, 16, 0) },
            CloseButtonText = "Close",
            XamlRoot = Root.XamlRoot,
        });
        Activated -= Returned;
    }

    /// <summary>A registry that a policy has locked is no reason to stop.</summary>
    private void Quietly(Action action)
    {
        try { action(); }
        catch (Exception e) when (e is UnauthorizedAccessException or IOException or System.Security.SecurityException)
        {
            Toast(e.Message);
        }
    }

    /// <summary>Installed copies add themselves to Explorer's menu, unless that was turned off.</summary>
    private void KeepMenu()
    {
        if (!File.Exists(Path.Combine(AppContext.BaseDirectory, "unins000.exe"))) return;
        var wanted = settings.ExplorerMenu;
        Task.Run(() =>
        {
            try
            {
                if (wanted) DefaultApps.InMenu = true;
                DefaultApps.KeepDeclined();
            }
            catch (Exception e) when (e is UnauthorizedAccessException or IOException or System.Security.SecurityException) { }
        });
    }
}
