using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Graphics.Imaging;
using Windows.Storage;

namespace Periscope;

public enum Kind { Other = 0, Image = 1, Video = 2, Audio = 3, Text = 4, Folder = 5 }

/// <summary>What a folder's files are ordered by; the values match the core's.</summary>
public enum SortOrder { Name = 0, Date = 1, Size = 2 }

/// <summary>Pixels are premultiplied BGRA, ready for a WriteableBitmap.</summary>
public sealed record Frame(byte[] Pixels, int DelayMs);

public sealed record Picture(int Width, int Height, IReadOnlyList<Frame> Frames);

/// <summary>A format a file can be saved in, and how much must be downloaded first.</summary>
public sealed record ExportTarget(string Id, string Name, long Download);

/// <summary>The functions of periscope_core.dll; see core/include/periscope.h.</summary>
internal static unsafe class Native
{
    private const string Dll = "periscope_core";
    private const UnmanagedType Utf8 = UnmanagedType.LPUTF8Str;

    [DllImport(Dll)] public static extern IntPtr ps_folder_open_sorted([MarshalAs(Utf8)] string path, int sort, int descending, int mediaOnly);
    [DllImport(Dll)] private static extern IntPtr ps_text([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern byte ps_editable([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_edit_open([MarshalAs(Utf8)] string path, out IntPtr error);
    [DllImport(Dll)] public static extern void ps_edit_free(IntPtr editor);
    [DllImport(Dll)] public static extern uint ps_edit_kind(IntPtr editor);
    [DllImport(Dll)] public static extern byte ps_edit_dirty(IntPtr editor);
    [DllImport(Dll)] public static extern IntPtr ps_edit_note(IntPtr editor);
    [DllImport(Dll)] public static extern IntPtr ps_edit_text(IntPtr editor);
    [DllImport(Dll)] public static extern IntPtr ps_edit_set_text(IntPtr editor, [MarshalAs(Utf8)] string text);
    [DllImport(Dll)] public static extern IntPtr ps_edit_cell(IntPtr editor, [MarshalAs(Utf8)] string sheet, nuint row, nuint column, out byte ok);
    [DllImport(Dll)] public static extern IntPtr ps_edit_set_cell(IntPtr editor, [MarshalAs(Utf8)] string sheet, nuint row, nuint column, [MarshalAs(Utf8)] string text, out byte ok);
    [DllImport(Dll)] public static extern IntPtr ps_edit_save(IntPtr editor);
    [DllImport(Dll)] public static extern nuint ps_edit_paragraphs(IntPtr editor);
    [DllImport(Dll)] public static extern IntPtr ps_edit_locked(IntPtr editor, nuint index);
    [DllImport(Dll)] public static extern int ps_scene_is_for([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_scene_open([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern void ps_scene_free(IntPtr scene);
    [DllImport(Dll)] public static extern nuint ps_scene_pages(IntPtr scene);
    [DllImport(Dll)] public static extern IntPtr ps_scene_page(IntPtr scene, nuint index, uint longSide, int bgra);
    [DllImport(Dll)] public static extern IntPtr ps_scene_view(IntPtr scene, float yaw, float pitch, float zoom, uint width, uint height, int bgra);
    [DllImport(Dll)] public static extern nuint ps_folder_count(IntPtr folder);
    [DllImport(Dll)] public static extern nuint ps_folder_index(IntPtr folder);
    [DllImport(Dll)] public static extern IntPtr ps_folder_path(IntPtr folder, nuint i);
    [DllImport(Dll)] public static extern void ps_folder_free(IntPtr folder);
    [DllImport(Dll)] public static extern int ps_kind([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_loader_new(int bgra);
    [DllImport(Dll)] public static extern IntPtr ps_loader_load(IntPtr loader, [MarshalAs(Utf8)] string path, out int status);
    [DllImport(Dll)] public static extern void ps_loader_prefetch(IntPtr loader, IntPtr* paths, nuint count);
    [DllImport(Dll)] public static extern uint ps_image_width(IntPtr image);
    [DllImport(Dll)] public static extern uint ps_image_height(IntPtr image);
    [DllImport(Dll)] public static extern nuint ps_image_frame_count(IntPtr image);
    [DllImport(Dll)] public static extern IntPtr ps_image_pixels(IntPtr image, nuint frame);
    [DllImport(Dll)] public static extern uint ps_image_delay_ms(IntPtr image, nuint frame);
    [DllImport(Dll)] public static extern void ps_image_free(IntPtr image);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate IntPtr Fallback(IntPtr path, uint max);

    [DllImport(Dll)] public static extern IntPtr ps_loader_quick_ready(IntPtr loader, [MarshalAs(Utf8)] string path, out int complete);
    [DllImport(Dll)] public static extern IntPtr ps_loader_quick(IntPtr loader, [MarshalAs(Utf8)] string path, out int status, out int complete);
    [DllImport(Dll)] public static extern void ps_loader_read_ahead(IntPtr loader, IntPtr* paths, nuint count);
    [DllImport(Dll)] public static extern void ps_loader_set_fallback(IntPtr loader, Fallback fallback);
    [DllImport(Dll)] public static extern IntPtr ps_image_new(uint width, uint height, byte* pixels);
    [DllImport(Dll)] public static extern IntPtr ps_loader_thumbnail(IntPtr loader, [MarshalAs(Utf8)] string path, uint max, out int status);
    [DllImport(Dll)] public static extern IntPtr ps_info([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern void ps_string_free(IntPtr text);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate int Progress(IntPtr context, ulong done, ulong total);

    [DllImport(Dll)] private static extern IntPtr ps_update_check([MarshalAs(Utf8)] string current, int package, out int status);
    [DllImport(Dll)] private static extern IntPtr ps_update_download([MarshalAs(Utf8)] string update, [MarshalAs(Utf8)] string folder, Progress progress, IntPtr context, out int status);

    [DllImport(Dll)] private static extern IntPtr ps_export_targets([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_export(IntPtr loader, [MarshalAs(Utf8)] string path, [MarshalAs(Utf8)] string id, [MarshalAs(Utf8)] string folder, Progress progress, IntPtr context, out int status);
    [DllImport(Dll)] private static extern IntPtr ps_playable([MarshalAs(Utf8)] string path, Progress progress, IntPtr context, out int status);
    [DllImport(Dll)] private static extern long ps_playable_download();
    [DllImport(Dll)] private static extern IntPtr ps_explain([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern nuint ps_exporting(IntPtr loader);
    [DllImport(Dll)] public static extern void ps_export_stop(IntPtr loader);

    [DllImport(Dll)] public static extern void ps_show_hidden(int show);
    [DllImport(Dll)] private static extern IntPtr ps_type_groups();

    /// <summary>Kinds of files to pick between, each with its extensions.</summary>
    public static List<(string Name, string[] Types)> TypeGroups() =>
        Take(ps_type_groups()).Split('\n', StringSplitOptions.RemoveEmptyEntries)
            .Select(line => line.Split('\t'))
            .Select(parts => (parts[0], parts[1..])).ToList();

    /// <summary>The formats a file can be saved in, the likeliest first. Reads the file.</summary>
    public static List<ExportTarget> ExportTargets(string path)
    {
        var targets = new List<ExportTarget>();
        foreach (var line in Take(ps_export_targets(path)).Split('\n'))
        {
            var parts = line.Split('\t');
            if (parts.Length == 3 && long.TryParse(parts[2], out var download))
                targets.Add(new ExportTarget(parts[0], parts[1], download));
        }
        return targets;
    }

    /// <summary>Why a file that failed to load is not shown.</summary>
    public static string Explain(string path) => Take(ps_explain(path));

    /// <summary>Bytes to download before Playable can work, or null if it never can.</summary>
    public static long? PlayableDownload() => ps_playable_download() is >= 0 and var size ? size : null;

    /// <summary>
    /// Makes a copy, kept in the cache, of a video or sound that Windows cannot
    /// play. Status and progress as for an export.
    /// </summary>
    public static (int Status, string Text) Playable(string path, Func<double, bool> progress)
    {
        Progress report = (_, done, total) => progress((double)done / Math.Max(total, 1)) ? 1 : 0;
        var text = Take(ps_playable(path, report, IntPtr.Zero, out var status));
        GC.KeepAlive(report);
        return (status, text);
    }

    /// <summary>Null for no error.</summary>
    internal static string? TakeError(IntPtr text) => text == IntPtr.Zero ? null : Take(text);

    internal static string Take(IntPtr text)
    {
        if (text == IntPtr.Zero) return "";
        var result = Marshal.PtrToStringUTF8(text)!;
        ps_string_free(text);
        return result;
    }

    /// <summary>Status 1 comes with "version, address, size, checksum", 2 with why it failed.</summary>
    public static (int Status, string Text) CheckForUpdate(string current, int package)
    {
        var text = Take(ps_update_check(current, package, out var status));
        return (status, text);
    }

    /// <summary>Status 0 comes with the file's path, 2 with why it failed.</summary>
    public static (int Status, string Text) DownloadUpdate(string update, string folder, Progress progress)
    {
        var text = Take(ps_update_download(update, folder, progress, IntPtr.Zero, out var status));
        GC.KeepAlive(progress);
        return (status, text);
    }

    [DllImport(Dll)] private static extern IntPtr ps_table_open([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern void ps_table_free(IntPtr table);
    [DllImport(Dll)] public static extern nuint ps_table_sheets(IntPtr table);
    [DllImport(Dll)] private static extern IntPtr ps_table_name(IntPtr table, nuint sheet);
    [DllImport(Dll)] public static extern nuint ps_table_rows(IntPtr table, nuint sheet);
    [DllImport(Dll)] public static extern nuint ps_table_columns(IntPtr table, nuint sheet);
    [DllImport(Dll)] public static extern int ps_table_cut(IntPtr table, nuint sheet);
    [DllImport(Dll)] public static extern uint ps_table_width(IntPtr table, nuint sheet, nuint column);
    [DllImport(Dll)] private static extern IntPtr ps_table_row(IntPtr table, nuint sheet, nuint row);
    [DllImport(Dll)] private static extern IntPtr ps_document_rtf([MarshalAs(Utf8)] string path, int dark);

    public static IntPtr TableOpen(string path) => ps_table_open(path);
    public static string TableName(IntPtr table, int sheet) => Take(ps_table_name(table, (nuint)sheet));
    public static string TableRow(IntPtr table, int sheet, int row) => Take(ps_table_row(table, (nuint)sheet, (nuint)row));

    /// <summary>A document set out as RTF, or empty if the file is not one.</summary>
    public static string DocumentRtf(string path, bool dark) => Take(ps_document_rtf(path, dark ? 1 : 0));

    /// <summary>File details as label and value pairs.</summary>
    public static List<(string Label, string Value)> Info(string path)
    {
        var rows = new List<(string, string)>();
        var text = ps_info(path);
        if (text == IntPtr.Zero) return rows;
        foreach (var line in Marshal.PtrToStringUTF8(text)!.Split('\n'))
        {
            var parts = line.Split('\t', 2);
            if (parts.Length == 2) rows.Add((parts[0], parts[1]));
        }
        ps_string_free(text);
        return rows;
    }

    public static Kind KindOf(string path) => (Kind)ps_kind(path);

    /// <summary>What to show for a file with no picture and nothing to play.</summary>
    public static string Text(string path) => Take(ps_text(path));

    public static (List<string> Files, int Index)? OpenFolder(string path, SortOrder sort, bool descending, bool mediaOnly)
    {
        var folder = ps_folder_open_sorted(path, (int)sort, descending ? 1 : 0, mediaOnly ? 1 : 0);
        if (folder == IntPtr.Zero) return null;
        try
        {
            var files = new List<string>();
            for (nuint i = 0; i < ps_folder_count(folder); i++)
                files.Add(Marshal.PtrToStringUTF8(ps_folder_path(folder, i))!);
            return (files, (int)ps_folder_index(folder));
        }
        finally { ps_folder_free(folder); }
    }
}

/// <summary>Decodes pictures. Thread safe; lives as long as the app.</summary>
public sealed class Loader
{
    private readonly IntPtr handle = Native.ps_loader_new(1);

    /// <summary>Kept alive for as long as the core may call it.</summary>
    private static readonly Native.Fallback fallback = QuickFromWindows;

    public Loader() => Native.ps_loader_set_fallback(handle, fallback);

    public unsafe void Prefetch(IReadOnlyList<string> paths) =>
        WithPaths(paths, (first, count) => Native.ps_loader_prefetch(handle, (IntPtr*)first, count));

    /// <summary>Screen-sized pictures to make ready, most urgent first.</summary>
    public unsafe void ReadAhead(IReadOnlyList<string> paths) =>
        WithPaths(paths, (first, count) => Native.ps_loader_read_ahead(handle, (IntPtr*)first, count));

    private static unsafe void WithPaths(IReadOnlyList<string> paths, Action<nint, nuint> call)
    {
        var pointers = paths.Select(Marshal.StringToCoTaskMemUTF8).ToArray();
        try
        {
            fixed (IntPtr* first = pointers)
                call((nint)first, (nuint)pointers.Length);
        }
        finally
        {
            foreach (var p in pointers) Marshal.FreeCoTaskMem(p);
        }
    }

    public async Task<Picture> LoadAsync(string path)
    {
        var (picture, status) = await Task.Run(() => FromCore(path));
        if (picture != null) return picture;
        if (status == 1) return await FromWindows(path);
        throw new InvalidDataException(Native.Explain(path));
    }

    /// <summary>
    /// A picture ready to show this instant, full or screen-sized. Complete
    /// means there is nothing more to load.
    /// </summary>
    public (Picture Picture, bool Complete)? QuickReady(string path)
    {
        var image = Native.ps_loader_quick_ready(handle, path, out var complete);
        return image == IntPtr.Zero ? null : (Take(image), complete != 0);
    }

    /// <summary>As QuickReady, but makes the picture if need be.</summary>
    public Task<(Picture Picture, bool Complete)?> QuickAsync(string path) => Task.Run<(Picture, bool)?>(() =>
    {
        var image = Native.ps_loader_quick(handle, path, out _, out var complete);
        return image == IntPtr.Zero ? null : (Take(image), complete != 0);
    });

    /// <summary>A small picture from the core, or null if it cannot make one.</summary>
    public Task<Picture?> ThumbnailAsync(string path, int size) => Task.Run(() =>
    {
        var image = Native.ps_loader_thumbnail(handle, path, (uint)size, out _);
        return image == IntPtr.Zero ? null : Take(image);
    });

    /// <summary>
    /// Saves a file in another format. Blocks. Status 0 comes with the new
    /// file's path, 2 with why it failed. Progress returns false to stop.
    /// </summary>
    public (int Status, string Text) Export(string path, string id, string folder, Func<double, bool> progress)
    {
        Native.Progress report = (_, done, total) => progress((double)done / Math.Max(total, 1)) ? 1 : 0;
        var text = Native.Take(Native.ps_export(handle, path, id, folder, report, IntPtr.Zero, out var status));
        GC.KeepAlive(report);
        return (status, text);
    }

    /// <summary>How many exports are under way.</summary>
    public int Exporting => (int)Native.ps_exporting(handle);

    /// <summary>Stops them all, for the app to close.</summary>
    public void StopExports() => Native.ps_export_stop(handle);

    private (Picture?, int) FromCore(string path)
    {
        var image = Native.ps_loader_load(handle, path, out var status);
        return image == IntPtr.Zero ? (null, status) : (Take(image), 0);
    }

    /// <summary>A drawn page or model, if it was made.</summary>
    internal static Picture? TakeOrNull(IntPtr image) => image == IntPtr.Zero ? null : Take(image);

    /// <summary>Copies a picture out of the core and frees the core's one.</summary>
    private static Picture Take(IntPtr image)
    {
        try
        {
            var width = (int)Native.ps_image_width(image);
            var height = (int)Native.ps_image_height(image);
            var frames = new List<Frame>();
            for (nuint i = 0; i < Native.ps_image_frame_count(image); i++)
            {
                var pixels = GC.AllocateUninitializedArray<byte>(checked(width * height * 4));
                Marshal.Copy(Native.ps_image_pixels(image, i), pixels, 0, pixels.Length);
                frames.Add(new Frame(pixels, (int)Native.ps_image_delay_ms(image, i)));
            }
            return new Picture(width, height, frames);
        }
        finally { Native.ps_image_free(image); }
    }

    /// <summary>
    /// Quick pictures of what only Windows reads, for the core's read-ahead.
    /// Runs on its threads, so nothing may be thrown.
    /// </summary>
    private static unsafe IntPtr QuickFromWindows(IntPtr path, uint max)
    {
        try
        {
            var name = Marshal.PtrToStringUTF8(path)!;
            var file = StorageFile.GetFileFromPathAsync(name).AsTask().GetAwaiter().GetResult();
            using var stream = file.OpenReadAsync().AsTask().GetAwaiter().GetResult();
            var decoder = BitmapDecoder.CreateAsync(stream).AsTask().GetAwaiter().GetResult();
            var scale = Math.Min(1.0, (double)max / Math.Max(decoder.PixelWidth, decoder.PixelHeight));
            var transform = new BitmapTransform
            {
                ScaledWidth = Math.Max(1, (uint)(decoder.PixelWidth * scale)),
                ScaledHeight = Math.Max(1, (uint)(decoder.PixelHeight * scale)),
                InterpolationMode = BitmapInterpolationMode.Fant,
            };
            var data = decoder.GetPixelDataAsync(
                BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, transform,
                ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb)
                .AsTask().GetAwaiter().GetResult();
            // The size asked for is before any turning.
            var turned = decoder.OrientedPixelWidth != decoder.PixelWidth;
            var width = turned ? transform.ScaledHeight : transform.ScaledWidth;
            var height = turned ? transform.ScaledWidth : transform.ScaledHeight;
            var pixels = data.DetachPixelData();
            if (pixels.Length != width * height * 4) return IntPtr.Zero;
            fixed (byte* first = pixels)
                return Native.ps_image_new(width, height, first);
        }
        catch (Exception)
        {
            return IntPtr.Zero;
        }
    }

    /// <summary>Windows codecs cover HEIC, AVIF and more, where installed.</summary>
    private static async Task<Picture> FromWindows(string path)
    {
        try
        {
            var file = await StorageFile.GetFileFromPathAsync(path);
            using var stream = await file.OpenReadAsync();
            var decoder = await BitmapDecoder.CreateAsync(stream);
            var data = await decoder.GetPixelDataAsync(
                BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, new BitmapTransform(),
                ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb);
            var frame = new Frame(data.DetachPixelData(), 0);
            return new Picture(
                (int)decoder.OrientedPixelWidth, (int)decoder.OrientedPixelHeight, new[] { frame });
        }
        catch (Exception e)
        {
            var ours = Path.GetExtension(path).ToLowerInvariant() is not
                (".heic" or ".heif" or ".hif" or ".avif" or ".jxl");
            throw new InvalidDataException(
                ours || new FileInfo(path) is not { Exists: true, Length: > 0 }
                    ? Native.Explain(path)
                    : "Windows needs an extension from the Microsoft Store for this kind of picture. " +
                      "Look there for HEIF, AV1 or JPEG XL.", e);
        }
    }
}

/// <summary>A file open for editing. Nothing reaches the disk until Save.</summary>
public sealed class EditFile : IDisposable
{
    private IntPtr handle;

    private EditFile(IntPtr handle) => this.handle = handle;

    public static bool Editable(string path) => Native.ps_editable(path) != 0;

    public static (EditFile? File, string Why) Open(string path)
    {
        var handle = Native.ps_edit_open(path, out var why);
        return handle == IntPtr.Zero ? (null, Native.Take(why)) : (new EditFile(handle), "");
    }

    /// <summary>0 text, 1 spreadsheet, 2 paragraphs.</summary>
    public int Kind => (int)Native.ps_edit_kind(handle);
    public bool Dirty => Native.ps_edit_dirty(handle) != 0;
    public string Note => Native.Take(Native.ps_edit_note(handle));
    public string Text => Native.Take(Native.ps_edit_text(handle));

    /// <summary>Null if taken, else why not.</summary>
    public string? SetText(string text) => Native.TakeError(Native.ps_edit_set_text(handle, text));

    public (bool Ok, string Text) Cell(string sheet, int row, int column)
    {
        var answer = Native.ps_edit_cell(handle, sheet, (nuint)row, (nuint)column, out var ok);
        return (ok != 0, Native.Take(answer));
    }

    public (bool Ok, string Text) SetCell(string sheet, int row, int column, string text)
    {
        var answer = Native.ps_edit_set_cell(handle, sheet, (nuint)row, (nuint)column, text, out var ok);
        return (ok != 0, Native.Take(answer));
    }

    public string? Save() => Native.TakeError(Native.ps_edit_save(handle));

    /// <summary>Why each paragraph that cannot be changed cannot, by line.</summary>
    public Dictionary<int, string> Locks()
    {
        var locks = new Dictionary<int, string>();
        var count = (int)Native.ps_edit_paragraphs(handle);
        for (var i = 0; i < count; i++)
            if (Native.TakeError(Native.ps_edit_locked(handle, (nuint)i)) is { } why)
                locks[i] = why;
        return locks;
    }

    public void Dispose()
    {
        if (handle != IntPtr.Zero) Native.ps_edit_free(handle);
        handle = IntPtr.Zero;
    }
}

/// <summary>A spreadsheet held open by the core.</summary>
public sealed class TableFile : IDisposable
{
    private IntPtr handle;

    private TableFile(IntPtr handle) => this.handle = handle;

    /// <summary>Null if the file is not a spreadsheet that can be read. Blocks.</summary>
    public static TableFile? Open(string path)
    {
        var handle = Native.TableOpen(path);
        return handle == IntPtr.Zero ? null : new TableFile(handle);
    }

    public int Sheets => (int)Native.ps_table_sheets(handle);
    public string Name(int sheet) => Native.TableName(handle, sheet);
    public int Rows(int sheet) => (int)Native.ps_table_rows(handle, (nuint)sheet);
    public int Columns(int sheet) => (int)Native.ps_table_columns(handle, (nuint)sheet);
    public bool Cut(int sheet) => Native.ps_table_cut(handle, (nuint)sheet) != 0;
    public int Width(int sheet, int column) => (int)Native.ps_table_width(handle, (nuint)sheet, (nuint)column);

    /// <summary>Each cell's words, and whether it is a number.</summary>
    public (string Text, bool Number)[] Row(int sheet, int row) =>
        Array.ConvertAll(Native.TableRow(handle, sheet, row).Split('\t'),
            cell => cell.StartsWith('\u0001') ? (cell[1..], true) : (cell, false));

    public void Dispose()
    {
        if (handle != IntPtr.Zero) Native.ps_table_free(handle);
        handle = IntPtr.Zero;
    }
}
