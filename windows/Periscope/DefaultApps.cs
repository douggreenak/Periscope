using Microsoft.Win32;

namespace Periscope;

/// <summary>
/// Which types open in Periscope, kept in the user's part of the registry. A
/// type whose program was picked by the user is Windows' to change, in its own
/// windows, and this never tries to get round that.
/// </summary>
internal static class DefaultApps
{
    private const string Classes = @"Software\Classes\", Ours = "Periscope.Media";
    /// <summary>What each type belonged to before.</summary>
    private const string Before = @"Software\Periscope\Before";
    /// <summary>Types turned off. Windows opens a type that nothing else claims in
    /// whatever has offered to, so for these Periscope must not even offer.</summary>
    private const string Declined = @"Software\Periscope\Declined";
    /// <summary>Types that Windows would not hand over.</summary>
    private const string Refused = @"Software\Periscope\Refused";
    private static readonly string[] MenuKeys = { @"*\shell\Periscope", @"Directory\shell\Periscope", @"Directory\Background\shell\Periscope" };

    private static string Exe => Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "Periscope.exe");

    public static List<(string Name, string[] Types)> Groups { get; } =
        Native.TypeGroups();

    /// <summary>Tells Windows that Periscope can open all of these.</summary>
    public static void Register()
    {
        using var user = Registry.CurrentUser;
        Set(user, Classes + Ours, "", "Periscope file");
        Set(user, Classes + Ours + @"\DefaultIcon", "", $"{Exe},0");
        Set(user, Classes + Ours + @"\shell\open\command", "", $"\"{Exe}\" \"%1\"");
        const string capabilities = @"Software\Periscope\Capabilities";
        Set(user, capabilities, "ApplicationName", "Periscope");
        Set(user, capabilities, "ApplicationDescription", "Fast viewer for every kind of file");
        Set(user, @"Software\RegisteredApplications", "Periscope", capabilities);
        using var declined = user.OpenSubKey(Declined);
        foreach (var type in Groups.SelectMany(g => g.Types))
        {
            if (declined?.GetValue(type) != null) continue;
            Set(user, $@"{Classes}.{type}\OpenWithProgids", Ours, "");
            Set(user, capabilities + @"\FileAssociations", "." + type, Ours);
        }
        Shell.AssociationsChanged();
    }

    /// <summary>Takes back the offer to open the types turned off, which an update makes anew.</summary>
    public static void KeepDeclined()
    {
        using var declined = Registry.CurrentUser.OpenSubKey(Declined);
        foreach (var type in declined?.GetValueNames() ?? Array.Empty<string>()) Withdraw(type);
    }

    private static void Withdraw(string type)
    {
        using var key = Registry.CurrentUser.OpenSubKey($@"{Classes}.{type}\OpenWithProgids", true);
        key?.DeleteValue(Ours, false);
    }

    private static void Set(RegistryKey root, string path, string name, string value)
    {
        using var key = root.CreateSubKey(path);
        if (key.GetValue(name) as string != value) key.SetValue(name, value);
    }

    /// <param name="extension">With its dot.</param>
    public static bool IsOurs(string extension) =>
        extension.Length > 1 && Shell.ProgramId(extension) == Ours;

    /// <summary>Whether Windows was asked for it and left it with another program.</summary>
    public static bool IsHeld(string type)
    {
        using var refused = Registry.CurrentUser.OpenSubKey(Refused);
        return refused?.GetValue(type) != null && !IsOurs("." + type);
    }

    /// <summary>
    /// Makes Periscope the default for a type, or gives the type back. False if
    /// the user has picked its program, so that only they can change it.
    /// </summary>
    public static bool Set(string type, bool on)
    {
        if (IsOurs("." + type) == on) return true;
        using var key = Registry.CurrentUser.CreateSubKey($"{Classes}.{type}");
        using var before = Registry.CurrentUser.CreateSubKey(Before);
        using var declined = Registry.CurrentUser.CreateSubKey(Declined);
        var now = key.GetValue("") as string;
        if (on)
        {
            declined.DeleteValue(type, false);
            Set(Registry.CurrentUser, $@"{Classes}.{type}\OpenWithProgids", Ours, "");
            if (now != Ours)
            {
                before.SetValue(type, now ?? "");
                key.SetValue("", Ours);
            }
        }
        else if (now == Ours) GiveBack(key, before, type);
        if (IsOurs("." + type) == on) return true;
        if (!on)
        {
            Withdraw(type);
            declined.SetValue(type, "");
            if (!IsOurs("." + type)) return true;
            // The user's own choice stands, so the offer behind it must too.
            Set(Registry.CurrentUser, $@"{Classes}.{type}\OpenWithProgids", Ours, "");
            declined.DeleteValue(type, false);
            return false;
        }
        // It had no effect, so nothing is left behind.
        if (key.GetValue("") as string == Ours) GiveBack(key, before, type);
        Set(Registry.CurrentUser, Refused, type, "");
        return false;
    }

    private static void GiveBack(RegistryKey key, RegistryKey before, string type)
    {
        if (before.GetValue(type) is string { Length: > 0 } had) key.SetValue("", had);
        else key.DeleteValue("", false);
        before.DeleteValue(type, false);
    }

    /// <summary>"Open in Periscope" on right-clicking a file or folder in Explorer.</summary>
    public static bool InMenu
    {
        get
        {
            using var key = Registry.CurrentUser.OpenSubKey(Classes + MenuKeys[0]);
            return key != null;
        }
        set
        {
            foreach (var path in MenuKeys)
            {
                if (!value)
                {
                    Registry.CurrentUser.DeleteSubKeyTree(Classes + path, false);
                    continue;
                }
                Set(Registry.CurrentUser, Classes + path, "", "Open in Periscope");
                Set(Registry.CurrentUser, Classes + path, "Icon", $"{Exe},0");
                // A window for each of a hundred files would help nobody.
                Set(Registry.CurrentUser, Classes + path, "MultiSelectModel", "Single");
                // The background of a folder has no file, only the folder it is.
                Set(Registry.CurrentUser, Classes + path + @"\command", "", $"\"{Exe}\" \"%V\"");
            }
        }
    }

    /// <summary>Everything put in the registry goes, as Periscope is being removed.</summary>
    public static void Unregister()
    {
        InMenu = false;
        using (var before = Registry.CurrentUser.OpenSubKey(Before, true))
            foreach (var type in before?.GetValueNames() ?? Array.Empty<string>())
            {
                using var key = Registry.CurrentUser.OpenSubKey($"{Classes}.{type}", true);
                if (key?.GetValue("") as string == Ours) GiveBack(key, before!, type);
            }
        foreach (var type in Groups.SelectMany(g => g.Types))
            Withdraw(type);
        Registry.CurrentUser.DeleteSubKeyTree(Classes + Ours, false);
        Registry.CurrentUser.DeleteSubKeyTree(@"Software\Periscope", false);
        using (var apps = Registry.CurrentUser.OpenSubKey(@"Software\RegisteredApplications", true))
            apps?.DeleteValue("Periscope", false);
        Shell.AssociationsChanged();
    }
}
