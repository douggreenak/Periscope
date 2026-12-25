using System.Runtime.InteropServices;
using System.Text;

namespace Periscope;

internal static class Shell
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct FileOperation
    {
        public IntPtr Window;
        public uint Function;
        public string From;
        public string? To;
        public ushort Flags;
        public bool Aborted;
        public IntPtr NameMappings;
        public string? Title;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ShellInfo
    {
        public IntPtr Icon;
        public int Index;
        public uint Attributes;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string Type;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr SHGetFileInfoW(string path, uint attributes, ref ShellInfo info, uint size, uint what);

    /// <summary>What Explorer says in its Type column, such as "PNG File".</summary>
    public static string TypeName(string path)
    {
        const uint TypeOnly = 0x400;
        var info = new ShellInfo();
        return SHGetFileInfoW(path, 0, ref info, (uint)Marshal.SizeOf<ShellInfo>(), TypeOnly) == IntPtr.Zero
            ? "" : info.Type;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct OpenAs
    {
        public string File;
        public string? Class;
        public int Flags;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHOpenWithDialog(IntPtr window, ref OpenAs info);

    /// <summary>Asks which app to open the file with, such as an editor.</summary>
    public static void OpenWith(IntPtr window, string path)
    {
        // Run the chosen app now.
        const int Execute = 4;
        var info = new OpenAs { File = path, Flags = Execute };
        SHOpenWithDialog(window, ref info);
    }

    /// <summary>Opens Periscope's page of default apps in Windows Settings.</summary>
    public static void DefaultAppSettings() =>
        System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(
            "ms-settings:defaultapps?registeredAppUser=Periscope") { UseShellExecute = true })?.Dispose();

    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    private static extern int AssocQueryStringW(uint flags, int what, string of, string? extra, StringBuilder? text, ref uint length);

    private static string Query(int what, string extension)
    {
        // Not looking inside the program keeps this quick.
        const uint NoTruncate = 0x20, IgnoreUnknown = 0x400;
        uint length = 260;
        var text = new StringBuilder((int)length);
        return AssocQueryStringW(NoTruncate | IgnoreUnknown, what, extension, null, text, ref length) == 0
            ? text.ToString() : "";
    }

    /// <summary>The program identifier a type opens in, with the user's own choice taken into account.</summary>
    public static string ProgramId(string extension) => Query(20, extension);

    /// <summary>The name of the app a type opens in, or nothing.</summary>
    public static string ProgramName(string extension) => ProgramId(extension).Length == 0 ? "" : Query(4, extension);

    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(int what, uint flags, IntPtr one, IntPtr two);

    public static void AssociationsChanged() => SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct Execution
    {
        public int Size;
        public uint Mask;
        public IntPtr Window;
        public string Verb;
        public string File;
        public string? Parameters;
        public string? Directory;
        public int Show;
        public IntPtr Instance;
        public IntPtr List;
        public string? Class;
        public IntPtr Key;
        public uint HotKey;
        public IntPtr Icon;
        public IntPtr Process;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern bool ShellExecuteExW(ref Execution execution);

    /// <summary>Explorer's own window about a file.</summary>
    public static void Properties(IntPtr window, string path)
    {
        const uint InvokeList = 0xC;
        var execution = new Execution
        {
            Size = Marshal.SizeOf<Execution>(),
            Mask = InvokeList,
            Window = window,
            Verb = "properties",
            File = path,
            Show = 5,
        };
        ShellExecuteExW(ref execution);
    }

    /// <summary>Runs on a thread the shell can show its own windows from.</summary>
    public static Task Run(Action work)
    {
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            try
            {
                work();
                done.SetResult();
            }
            catch (Exception e) { done.SetException(e); }
        }) { IsBackground = false };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return done.Task;
    }

    public static bool Exists(string path) => File.Exists(path) || Directory.Exists(path);

    public static bool Same(string? one, string? two) =>
        string.Equals(one?.TrimEnd('\\'), two?.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase);

    public static bool Inside(string path, string folder) =>
        path.StartsWith(folder.TrimEnd('\\') + "\\", StringComparison.OrdinalIgnoreCase);

    /// <summary>A name nothing has yet, as Explorer makes them: "a - Copy", then "a - Copy (2)".</summary>
    public static string Free(string path)
    {
        if (!Exists(path)) return path;
        var isFolder = Directory.Exists(path);
        var extension = isFolder ? "" : Path.GetExtension(path);
        var name = isFolder ? Path.GetFileName(path) : Path.GetFileNameWithoutExtension(path);
        var folder = Path.GetDirectoryName(path)!;
        for (var n = 1; ; n++)
        {
            var made = Path.Combine(folder, $"{name} - Copy{(n == 1 ? "" : $" ({n})")}{extension}");
            if (!Exists(made)) return made;
        }
    }

    /// <summary>Opens the folder a file is in, with the file selected.</summary>
    public static void ShowInExplorer(string path) =>
        System.Diagnostics.Process.Start("explorer.exe", $"/select,\"{path}\"");

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHFileOperationW(ref FileOperation operation);

    private const uint MoveIt = 1, CopyIt = 2, DeleteIt = 3;
    private const ushort NoConfirmation = 0x10, AllowUndo = 0x40, NoNewFolderQuestion = 0x200, WarnIfPermanent = 0x4000;

    private static void Operate(IntPtr window, uint function, string from, string? to, ushort flags)
    {
        var operation = new FileOperation
        {
            Window = window,
            Function = function,
            // Lists end with an empty name.
            From = from + "\0",
            To = to == null ? null : to + "\0",
            Flags = flags,
        };
        var error = SHFileOperationW(ref operation);
        const int Cancelled = 1223, OldCancelled = 0x75;
        if (operation.Aborted || error is Cancelled or OldCancelled) throw new OperationCanceledException();
        if (error != 0)
            throw new IOException($"Windows could not do that with {Path.GetFileName(from.Split('\0')[0])} (error {error}).");
    }

    /// <summary>Moves to the Recycle Bin, asking first if they cannot go there.</summary>
    public static void Recycle(IntPtr window, IEnumerable<string> paths) =>
        Operate(window, DeleteIt, string.Join('\0', paths), null, AllowUndo | NoConfirmation | WarnIfPermanent);

    public static void Delete(IntPtr window, IEnumerable<string> paths) =>
        Operate(window, DeleteIt, string.Join('\0', paths), null, NoConfirmation);

    /// <summary>To a name nothing has, with Explorer's own progress if it takes long.</summary>
    public static void Copy(string from, string to) => Operate(IntPtr.Zero, CopyIt, from, to, NoNewFolderQuestion);

    public static void Move(string from, string to) => Operate(IntPtr.Zero, MoveIt, from, to, NoNewFolderQuestion);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHUpdateRecycleBinIcon();

    /// <summary>
    /// Brings back the newest thing in the Recycle Bin that came from
    /// <paramref name="path"/>. Each is a pair there: $I with where it was, and
    /// $R with the thing itself.
    /// </summary>
    public static void Restore(string path)
    {
        var user = System.Security.Principal.WindowsIdentity.GetCurrent().User?.Value ?? "";
        var bin = new DirectoryInfo(Path.Combine(Path.GetPathRoot(path)!, "$Recycle.Bin", user));
        (DateTime When, FileInfo Note, string Held)? newest = null;
        foreach (var note in bin.Exists ? bin.EnumerateFiles("$I*") : Array.Empty<FileInfo>())
        {
            var held = Path.Combine(bin.FullName, "$R" + note.Name[2..]);
            if (ReadNote(note.FullName) is not { } read || !Same(read.From, path) || !Exists(held)) continue;
            if (newest == null || read.When >= newest.Value.When) newest = (read.When, note, held);
        }
        if (newest is not { } found) throw new IOException("It is no longer in the Recycle Bin.");
        if (Exists(path)) throw new IOException($"{Path.GetFileName(path)} is there again.");
        if (Directory.Exists(found.Held)) Directory.Move(found.Held, path);
        else File.Move(found.Held, path);
        found.Note.Delete();
        SHUpdateRecycleBinIcon();
    }

    private static (DateTime When, string From)? ReadNote(string file)
    {
        try
        {
            using var reader = new BinaryReader(File.OpenRead(file), Encoding.Unicode);
            var version = reader.ReadInt64();
            reader.ReadInt64();
            var when = DateTime.FromFileTimeUtc(reader.ReadInt64());
            // Before Windows 10 the name had a fixed room.
            var length = version == 2 ? Math.Clamp(reader.ReadInt32(), 0, 32768) : 260;
            var name = Encoding.Unicode.GetString(reader.ReadBytes(length * 2));
            var end = name.IndexOf('\0');
            return (when, end < 0 ? name : name[..end]);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException)
        {
            return null;
        }
    }
}
