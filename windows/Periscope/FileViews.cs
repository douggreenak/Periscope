using System.Runtime.InteropServices;

namespace Periscope;

/// <summary>A 3D model or PDF held open. One drawing at a time.</summary>
public sealed class Scene : IDisposable
{
    private readonly object gate = new();
    private IntPtr handle;

    /// <summary>Zero for a model.</summary>
    public int Pages { get; }

    private Scene(IntPtr handle)
    {
        this.handle = handle;
        Pages = (int)Native.ps_scene_pages(handle);
    }

    /// <summary>Null if the file is neither, or is damaged. Blocks.</summary>
    public static Scene? Open(string path)
    {
        var handle = Native.ps_scene_open(path);
        return handle == IntPtr.Zero ? null : new Scene(handle);
    }

    public Picture? Page(int index)
    {
        lock (gate)
            return handle == IntPtr.Zero ? null
                : Loader.TakeOrNull(Native.ps_scene_page(handle, (nuint)index, 2400, 1));
    }

    /// <summary>A model as turned.</summary>
    public Picture? View(float yaw, float pitch, float zoom, int width, int height)
    {
        lock (gate)
            return handle == IntPtr.Zero ? null
                : Loader.TakeOrNull(Native.ps_scene_view(handle, yaw, pitch, zoom, (uint)width, (uint)height, 1));
    }

    public void Dispose()
    {
        // Waits for a drawing under way, which may be on another thread.
        Task.Run(() =>
        {
            lock (gate)
            {
                if (handle != IntPtr.Zero) Native.ps_scene_free(handle);
                handle = IntPtr.Zero;
            }
        });
    }
}
