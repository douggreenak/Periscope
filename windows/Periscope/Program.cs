using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace Periscope;

public static class Program
{
    [STAThread]
    private static void Main(string[] arguments)
    {
        if (arguments is ["--unregister"])
        {
            // The uninstaller waits for this, perhaps with no desktop to draw on.
            try { DefaultApps.Unregister(); }
            catch (Exception e) when (e is UnauthorizedAccessException or IOException or System.Security.SecurityException) { }
            return;
        }
        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(_ =>
        {
            SynchronizationContext.SetSynchronizationContext(
                new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            new App();
        });
    }
}
