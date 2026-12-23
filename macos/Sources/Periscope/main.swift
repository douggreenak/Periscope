import AppKit

let launched = Date()

final class AppDelegate: NSObject, NSApplicationDelegate {
    private let loader = Loader()
    private var viewer: ViewerController!
    private var requested: URL?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // Start decoding a file named on the command line before building the window.
        if let path = CommandLine.arguments.dropFirst().first, !path.hasPrefix("-") {
            requested = URL(fileURLWithPath: path).standardizedFileURL
            loader.prefetch([requested!])
        }
        NSApp.mainMenu = makeMenu()
        viewer = ViewerController(loader: loader)
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let viewer = self?.viewer, event.window === viewer.window else { return event }
            return viewer.handleKey(event) ? nil : event
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        viewer.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        if let url = requested { viewer.open(url) }
    }

    /// Files opened from Finder.
    func application(_ application: NSApplication, open urls: [URL]) {
        requested = nil
        if let url = urls.first {
            viewer.open(url)
            viewer.showWindow(nil)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func makeMenu() -> NSMenu {
        let bar = NSMenu()
        func menu(_ title: String, _ items: [NSMenuItem]) {
            let holder = NSMenuItem()
            let submenu = NSMenu(title: title)
            items.forEach { submenu.addItem($0) }
            holder.submenu = submenu
            bar.addItem(holder)
        }
        func item(
            _ title: String, _ action: Selector, _ key: String = "",
            _ modifiers: NSEvent.ModifierFlags = .command
        ) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers
            return item
        }
        typealias V = ViewerController
        menu("Periscope", [
            item("About Periscope", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
            .separator(),
            item("Hide Periscope", #selector(NSApplication.hide(_:)), "h"),
            item("Quit Periscope", #selector(NSApplication.terminate(_:)), "q"),
        ])
        menu("File", [
            item("Open…", #selector(V.openDocument(_:)), "o"),
            item("Show in Finder", #selector(V.showInFinder(_:)), "r"),
            item("Move to Trash", #selector(V.moveToTrash(_:)), "\u{8}"),
            .separator(),
            item("Close", #selector(NSWindow.performClose(_:)), "w"),
        ])
        menu("Edit", [item("Copy", #selector(V.copy(_:)), "c")])
        menu("View", [
            item("Fit to Window", #selector(V.fitToWindow(_:)), "9"),
            item("Actual Size", #selector(V.actualSize(_:)), "0"),
            item("Zoom In", #selector(V.zoomIn(_:)), "+"),
            item("Zoom Out", #selector(V.zoomOut(_:)), "-"),
            .separator(),
            item("Show Thumbnails", #selector(V.toggleStrip(_:))),
            item("Show Details", #selector(V.toggleDetails(_:))),
            .separator(),
            item("Rotate Right", #selector(V.rotateRight(_:))),
            item("Rotate Left", #selector(V.rotateLeft(_:))),
            .separator(),
            item("Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ])
        menu("Go", [
            item("Previous", #selector(V.previousItem(_:))),
            item("Next", #selector(V.nextItem(_:))),
        ])
        return bar
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = AppDelegate()
app.delegate = delegate
app.run()
