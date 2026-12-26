using System.Diagnostics;
using System.IO.Compression;
using Microsoft.UI.Xaml.Controls;

namespace Periscope;

/// <summary>Offers newer releases and installs them over this copy.</summary>
public sealed partial class MainWindow
{
    /// <summary>Automatic checks are at least this far apart.</summary>
    private const long BetweenChecks = 20 * 60 * 60;

    private bool updating;

    private static string Version =>
        typeof(App).Assembly.GetName().Version?.ToString(3) ?? "0";

    private static string AppFolder => Path.TrimEndingDirectorySeparator(AppContext.BaseDirectory);

    /// <summary>Set up by the installer, as opposed to unzipped somewhere.</summary>
    private static bool Installed => File.Exists(Path.Combine(AppFolder, "unins000.exe"));

    private static long Now => DateTimeOffset.UtcNow.ToUnixTimeSeconds();

    private void WireUpdates()
    {
        UpdateButton.Click += (_, _) => CheckForUpdates(asked: true);
    }

    private Microsoft.UI.Dispatching.DispatcherQueueTimer? lookAgain;

    /// <summary>
    /// The daily check, a moment after start so it cannot slow the first picture,
    /// and again each hour for a window that is left open.
    /// </summary>
    private async void CheckForUpdatesSoon()
    {
        if (lookAgain != null) return;
        lookAgain = DispatcherQueue.CreateTimer();
        lookAgain.Interval = TimeSpan.FromHours(1);
        lookAgain.Tick += (_, _) => CheckIfDue();
        lookAgain.Start();
        await Task.Delay(TimeSpan.FromSeconds(3));
        CheckIfDue();
    }

    private void CheckIfDue()
    {
        // Never unasked over a slideshow, full screen or another question.
        if (asking || slideshow.IsEnabled || IsFullScreen) return;
        if (settings.AutoUpdate && Now - settings.UpdateChecked >= BetweenChecks)
            CheckForUpdates(asked: false);
    }

    /// <param name="asked">The user chose to check, so wants the answer whatever it is.</param>
    private async void CheckForUpdates(bool asked)
    {
        if (updating) return;
        updating = true;
        try
        {
            var package = Installed ? 3 : 4;
            var version = Version;
            var (status, text) = await Task.Run(() => Native.CheckForUpdate(version, package));
            if (status != 2)
            {
                settings.UpdateChecked = Now;
                SaveSettings();
            }
            if (status == 1) await Offer(text);
            else if (asked && status == 0)
                await Tell("Periscope is up to date", $"Version {version} is the newest.");
            else if (asked) await Tell("Could not check for updates", text);
        }
        finally { updating = false; }
    }

    private async Task Offer(string update)
    {
        var fields = update.Split('\t');
        if (fields.Length != 4 || !long.TryParse(fields[2], out var size)) return;
        var answer = await Ask(new ContentDialog
        {
            Title = $"Periscope {fields[0]} is available",
            Content = new TextBlock
            {
                Text = $"You have {Version}. The download is {size / 1_000_000 + 1} MB, " +
                    "and Periscope restarts when it is done.",
                TextWrapping = Microsoft.UI.Xaml.TextWrapping.Wrap,
            },
            PrimaryButtonText = "Update",
            CloseButtonText = "Later",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = Root.XamlRoot,
        });
        if (answer == ContentDialogResult.Primary) await Install(update);
    }

    /// <summary>Downloads, installs and restarts, showing how far it has got.</summary>
    private async Task Install(string update)
    {
        var folder = AppFolder;
        if (!Installed && !CanWrite(folder))
        {
            await Tell("Cannot update this copy",
                "Move Periscope to a folder you can write to, or use the installer.");
            return;
        }

        var bar = new ProgressBar { Maximum = 1, MinWidth = 320 };
        var dialog = new ContentDialog
        {
            Title = "Updating Periscope",
            Content = bar,
            CloseButtonText = "Cancel",
            XamlRoot = Root.XamlRoot,
        };
        var fraction = 0.0;
        var stop = false;
        var finished = false;
        dialog.Closing += (_, _) =>
        {
            if (!finished) Volatile.Write(ref stop, true);
        };
        var ticker = DispatcherQueue.CreateTimer();
        ticker.Interval = TimeSpan.FromMilliseconds(150);
        ticker.Tick += (_, _) => bar.Value = Volatile.Read(ref fraction);
        ticker.Start();
        var shown = Ask(dialog);

        var downloads = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "Periscope", "updates");
        var (status, text) = await Task.Run(() => Native.DownloadUpdate(update, downloads, (_, done, total) =>
        {
            Volatile.Write(ref fraction, (double)done / Math.Max(total, 1));
            return Volatile.Read(ref stop) ? 0 : 1;
        }));
        ticker.Stop();

        string? failure = status == 0 ? null : text;
        var staged = Path.Combine(downloads, "periscope-new");
        if (failure == null && !stop && !Installed)
        {
            try
            {
                await Task.Run(() =>
                {
                    if (Directory.Exists(staged)) Directory.Delete(staged, true);
                    ZipFile.ExtractToDirectory(text, staged);
                });
            }
            catch (Exception e) when (e is IOException or InvalidDataException or UnauthorizedAccessException)
            {
                failure = e.Message;
            }
        }
        var cancelled = stop;
        finished = true;
        dialog.Hide();
        await shown;
        if (cancelled) return;
        if (failure != null)
        {
            await Tell("The update failed", failure);
            return;
        }
        try
        {
            Restart(folder, Installed ? text : staged);
        }
        catch (System.ComponentModel.Win32Exception e)
        {
            await Tell("The update failed", e.Message);
        }
    }

    private static bool CanWrite(string folder)
    {
        try
        {
            using var probe = File.Create(
                Path.Combine(folder, ".periscope-write-test"), 1, FileOptions.DeleteOnClose);
            return true;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    /// <summary>
    /// Closes, and leaves a helper to replace the files once nothing holds them
    /// and to open the new copy on the same file.
    /// </summary>
    private void Restart(string folder, string source)
    {
        // Paths go in the environment, so none of them is ever read as script.
        const string script = """
            $ErrorActionPreference = 'Stop'
            Wait-Process -Id $env:PS_PID -Timeout 60 -ErrorAction SilentlyContinue
            if ($env:PS_INSTALLED -eq '1') {
                Start-Process -FilePath $env:PS_SOURCE -ArgumentList '/SILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLOSEAPPLICATIONS' -Wait
            } else {
                for ($i = 0; $i -lt 20; $i++) {
                    try { Copy-Item -Path (Join-Path $env:PS_SOURCE '*') -Destination $env:PS_FOLDER -Recurse -Force; break }
                    catch { Start-Sleep -Milliseconds 500 }
                }
                Remove-Item -LiteralPath $env:PS_SOURCE -Recurse -Force -ErrorAction SilentlyContinue
            }
            $exe = Join-Path $env:PS_FOLDER 'Periscope.exe'
            if ($env:PS_FILE) { Start-Process -FilePath $exe -ArgumentList ('"' + $env:PS_FILE + '"') }
            else { Start-Process -FilePath $exe }
            """;
        var start = new ProcessStartInfo("powershell.exe")
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            WorkingDirectory = Path.GetTempPath(),
        };
        foreach (var argument in new[] { "-NoProfile", "-NonInteractive", "-EncodedCommand",
            Convert.ToBase64String(System.Text.Encoding.Unicode.GetBytes(script)) })
            start.ArgumentList.Add(argument);
        start.Environment["PS_PID"] = Environment.ProcessId.ToString();
        start.Environment["PS_INSTALLED"] = Installed ? "1" : "0";
        start.Environment["PS_SOURCE"] = source;
        start.Environment["PS_FOLDER"] = folder;
        start.Environment["PS_FILE"] = CurrentFile ?? "";
        Process.Start(start);
        SaveSettings();
        loader.StopExports();
        Close();
    }
}
