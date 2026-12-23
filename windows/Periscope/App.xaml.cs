using Microsoft.UI.Xaml;

namespace Periscope;

public partial class App : Application
{
    private Window? window;

    public App() => InitializeComponent();

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var arguments = Environment.GetCommandLineArgs();
        var path = arguments.Length > 1 ? Path.GetFullPath(arguments[1]) : null;
        var loader = new Loader();
        // Start decoding the requested file while the window is being built.
        if (path != null) loader.Prefetch(new[] { path });
        window = new MainWindow(loader, path);
        window.Activate();
    }
}
