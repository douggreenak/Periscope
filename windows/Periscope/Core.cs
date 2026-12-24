using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Graphics.Imaging;
using Windows.Storage;

namespace Periscope;

public enum Kind { Other = 0, Image = 1, Video = 2 }

/// <summary>What a folder's files are ordered by; the values match the core's.</summary>
public enum SortOrder { Name = 0, Date = 1, Size = 2 }

/// <summary>Pixels are premultiplied BGRA, ready for a WriteableBitmap.</summary>
public sealed record Frame(byte[] Pixels, int DelayMs);

public sealed record Picture(int Width, int Height, IReadOnlyList<Frame> Frames);

/// <summary>The functions of periscope_core.dll; see core/include/periscope.h.</summary>
internal static unsafe class Native
{
    private const string Dll = "periscope_core";
    private const UnmanagedType Utf8 = UnmanagedType.LPUTF8Str;

    [DllImport(Dll)] public static extern IntPtr ps_folder_open_sorted([MarshalAs(Utf8)] string path, int sort, int descending);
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

    [DllImport(Dll)] public static extern int ps_loader_is_cached(IntPtr loader, [MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_loader_preview(IntPtr loader, [MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern IntPtr ps_loader_thumbnail(IntPtr loader, [MarshalAs(Utf8)] string path, uint max, out int status);
    [DllImport(Dll)] public static extern IntPtr ps_info([MarshalAs(Utf8)] string path);
    [DllImport(Dll)] public static extern void ps_string_free(IntPtr text);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate int Progress(IntPtr context, ulong done, ulong total);

    [DllImport(Dll)] private static extern IntPtr ps_update_check([MarshalAs(Utf8)] string current, int package, out int status);
    [DllImport(Dll)] private static extern IntPtr ps_update_download([MarshalAs(Utf8)] string update, [MarshalAs(Utf8)] string folder, Progress progress, IntPtr context, out int status);

    private static string Take(IntPtr text)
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

    public static (List<string> Files, int Index)? OpenFolder(string path, SortOrder sort, bool descending)
    {
        var folder = ps_folder_open_sorted(path, (int)sort, descending ? 1 : 0);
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

    public unsafe void Prefetch(IReadOnlyList<string> paths)
    {
        var pointers = paths.Select(Marshal.StringToCoTaskMemUTF8).ToArray();
        try
        {
            fixed (IntPtr* first = pointers)
                Native.ps_loader_prefetch(handle, first, (nuint)pointers.Length);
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
        throw new InvalidDataException("This file could not be read.");
    }

    public bool IsCached(string path) => Native.ps_loader_is_cached(handle, path) != 0;

    /// <summary>The camera's own preview, if the file has one.</summary>
    public Task<Picture?> PreviewAsync(string path) => Task.Run(() =>
    {
        var image = Native.ps_loader_preview(handle, path);
        return image == IntPtr.Zero ? null : Take(image);
    });

    /// <summary>A small picture from the core, or null if it cannot make one.</summary>
    public Task<Picture?> ThumbnailAsync(string path, int size) => Task.Run(() =>
    {
        var image = Native.ps_loader_thumbnail(handle, path, (uint)size, out _);
        return image == IntPtr.Zero ? null : Take(image);
    });

    private (Picture?, int) FromCore(string path)
    {
        var image = Native.ps_loader_load(handle, path, out var status);
        return image == IntPtr.Zero ? (null, status) : (Take(image), 0);
    }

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
            throw new InvalidDataException(
                "Windows has no decoder for this file. HEIC, AVIF and JPEG XL need the " +
                "matching extension from the Microsoft Store.", e);
        }
    }
}
