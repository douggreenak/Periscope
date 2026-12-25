using System.Text.Json;

namespace Periscope;

/// <summary>What is remembered between runs.</summary>
public sealed class Settings
{
    public int Width { get; set; }
    public int Height { get; set; }
    public bool Maximized { get; set; }
    public bool Thumbnails { get; set; } = true;
    public bool Details { get; set; }
    public SortOrder Sort { get; set; }
    public bool Descending { get; set; }
    public bool AutoUpdate { get; set; } = true;
    /// <summary>Leaves folders and other files out of the listing.</summary>
    public bool MediaOnly { get; set; }
    public bool ShowHidden { get; set; }
    /// <summary>Whether Explorer's right-click menu should offer Periscope.</summary>
    public bool ExplorerMenu { get; set; } = true;
    /// <summary>When updates were last looked for, in seconds since 1970.</summary>
    public long UpdateChecked { get; set; }

    /// <summary>The format last exported to, and the folder last chosen for it.</summary>
    public string ExportFormat { get; set; } = "";
    public string ExportFolder { get; set; } = "";
    /// <summary>Whether that folder was used, rather than the one being viewed.</summary>
    public bool ExportElsewhere { get; set; }

    private static string File => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Periscope", "settings.json");

    public static Settings Load()
    {
        try
        {
            return JsonSerializer.Deserialize<Settings>(System.IO.File.ReadAllText(File)) ?? new();
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException)
        {
            return new();
        }
    }

    /// <summary>Losing the settings only costs a window size, so errors are ignored.</summary>
    public void Save()
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(File)!);
            System.IO.File.WriteAllText(File, JsonSerializer.Serialize(this));
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }
}
