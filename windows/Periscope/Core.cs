using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Graphics.Imaging;
using Windows.Storage;

namespace Periscope;

public enum Kind { Other = 0, Image = 1, Video = 2 }

/// <summary>Pixels are premultiplied BGRA, ready for a WriteableBitmap.</summary>
public sealed record Frame(byte[] Pixels, int DelayMs);

public sealed record Picture(int Width, int Height, IReadOnlyList<Frame> Frames);

/// <summary>The functions of periscope_core.dll; see core/include/periscope.h.</summary>
internal static unsafe class Native
{
    private const string Dll = "periscope_core";
    private const UnmanagedType Utf8 = UnmanagedType.LPUTF8Str;

    [DllImport(Dll)] public static extern IntPtr ps_folder_open([MarshalAs(Utf8)] string path);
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

    public static Kind KindOf(string path) => (Kind)ps_kind(path);

    public static (List<string> Files, int Index)? OpenFolder(string path)
    {
        var folder = ps_folder_open(path);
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

    private (Picture?, int) FromCore(string path)
    {
        var image = Native.ps_loader_load(handle, path, out var status);
        if (image == IntPtr.Zero) return (null, status);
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
            return (new Picture(width, height, frames), 0);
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
