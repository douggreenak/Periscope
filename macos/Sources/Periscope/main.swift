import AppKit

let launched = Date()

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private let loader = Loader()
    private var viewer: ViewerController!
    private var requested: URL?
    private var updater: Updater!

    func applicationWillFinishLaunching(_ notification: Notification) {
        // Start decoding a file named on the command line before building the window.
        if let path = CommandLine.arguments.dropFirst().first, !path.hasPrefix("-") {
            requested = URL(fileURLWithPath: path).standardizedFileURL
            loader.prefetch([requested!])
        }
        viewer = ViewerController(loader: loader)
        updater = Updater(viewer: viewer)
        NSApp.mainMenu = makeMenu()
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let viewer = self?.viewer, event.window === viewer.window else { return event }
            return viewer.handleKey(event) ? nil : event
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        viewer.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        if let url = requested { viewer.open(url) }
        updater.checkSoon()
    }

    /// Files opened from Finder.
    func application(_ application: NSApplication, open urls: [URL]) {
        requested = nil
        if let url = urls.first {
            viewer.open(url)
            viewer.showWindow(nil)
        }
    }

    /// Fills Open With as it opens, for the file on screen at that moment.
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let url = viewer.current else { return }
        let apps = NSWorkspace.shared.urlsForApplications(toOpen: url)
            .filter { $0.standardizedFileURL != Bundle.main.bundleURL.standardizedFileURL }
        for app in apps.prefix(20) {
            let name = FileManager.default.displayName(atPath: app.path)
            let item = NSMenuItem(title: name, action: #selector(openIn(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = app
            let icon = NSWorkspace.shared.icon(forFile: app.path)
            icon.size = NSSize(width: 16, height: 16)
            item.image = icon
            menu.addItem(item)
        }
    }

    @objc private func openIn(_ item: NSMenuItem) {
        guard let url = viewer.current, let app = item.representedObject as? URL else { return }
        NSWorkspace.shared.open(
            [url], withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration())
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        viewer.mayClose() ? .terminateNow : .terminateCancel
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
        func sortMenu() -> NSMenuItem {
            let holder = NSMenuItem(title: "Sort By", action: nil, keyEquivalent: "")
            let sorting = NSMenu(title: "Sort By")
            for (order, title) in ["Name", "Date Changed", "Size"].enumerated() {
                let entry = item(title, #selector(V.sortBy(_:)))
                entry.tag = order
                sorting.addItem(entry)
            }
            sorting.addItem(.separator())
            sorting.addItem(item("Reverse Order", #selector(V.reverseOrder(_:))))
            holder.submenu = sorting
            return holder
        }
        /// Lists the other apps that open the current file, such as an editor.
        func openWith() -> NSMenuItem {
            let holder = NSMenuItem(title: "Open With", action: nil, keyEquivalent: "")
            let submenu = NSMenu(title: "Open With")
            submenu.delegate = self
            holder.submenu = submenu
            return holder
        }
        func updating(_ title: String, _ action: Selector) -> NSMenuItem {
            let entry = item(title, action)
            entry.target = updater
            return entry
        }
        menu("Periscope", [
            item("About Periscope", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
            updating("Check for Updates…", #selector(Updater.checkForUpdates(_:))),
            updating("Check Automatically", #selector(Updater.toggleAutomatic(_:))),
            .separator(),
            item("Hide Periscope", #selector(NSApplication.hide(_:)), "h"),
            item("Quit Periscope", #selector(NSApplication.terminate(_:)), "q"),
        ])
        menu("File", [
            item("Open…", #selector(V.openDocument(_:)), "o"),
            item("Export…", #selector(V.exportItem(_:)), "e"),
            item("Show in Finder", #selector(V.showInFinder(_:)), "r"),
            openWith(),
            item("Rename…", #selector(V.renameItem(_:))),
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
            item("Grid", #selector(V.toggleGrid(_:))),
            item("Slideshow", #selector(V.toggleSlideshow(_:))),
            .separator(),
            sortMenu(),
            .separator(),
            item("Show Thumbnails", #selector(V.toggleStrip(_:))),
            item("Show Details", #selector(V.toggleDetails(_:))),
            item("Photos and Videos Only", #selector(V.toggleMediaOnly(_:))),
            .separator(),
            item("Rotate Right", #selector(V.rotateRight(_:))),
            item("Rotate Left", #selector(V.rotateLeft(_:))),
            .separator(),
            item("Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ])
        menu("Go", [
            item("Previous", #selector(V.previousItem(_:))),
            item("Next", #selector(V.nextItem(_:))),
            item("Enclosing Folder", #selector(V.goUp(_:)), "\u{F700}"),
        ])
        menu("Help", [item("Keyboard Shortcuts", #selector(V.showShortcuts(_:)))])
        return bar
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = AppDelegate()
app.delegate = delegate
app.run()
