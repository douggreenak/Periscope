using System.Runtime.InteropServices;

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

    /// <summary>Opens the folder a file is in, with the file selected.</summary>
    public static void ShowInExplorer(string path) =>
        System.Diagnostics.Process.Start("explorer.exe", $"/select,\"{path}\"");

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHFileOperationW(ref FileOperation operation);

    /// <summary>Moves a file to the Recycle Bin, asking first if it cannot go there.</summary>
    public static bool Recycle(IntPtr window, string path)
    {
        const uint Delete = 3;
        const ushort AllowUndo = 0x40, NoConfirmation = 0x10, WarnIfPermanent = 0x4000;
        var operation = new FileOperation
        {
            Window = window,
            Function = Delete,
            From = path + "\0",
            Flags = AllowUndo | NoConfirmation | WarnIfPermanent,
        };
        return SHFileOperationW(ref operation) == 0 && !operation.Aborted;
    }
}
