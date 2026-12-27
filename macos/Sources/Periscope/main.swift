import AppKit

let launched = Date()

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    private let loader = Loader()
    private var viewer: ViewerController!
    private var requested: URL?
    private var opened = false
    private var updater: Updater!
    private let quickLook = QuickLook()
    private var settingsWindow: SettingsWindow?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // Start decoding a file named on the command line before building the window.
        if let path = CommandLine.arguments.dropFirst().first, !path.hasPrefix("-") {
            requested = URL(fileURLWithPath: path).standardizedFileURL
            loader.prefetch([requested!])
        }
        showHidden(UserDefaults.standard.bool(forKey: "hiddenFiles"))
        viewer = ViewerController(loader: loader)
        viewer.staysOpen = { [unowned self] in quickLook.isOn && !updater.restarting }
        viewer.onPeekEnd = { [unowned self] in endPeek(returning: true) }
        viewer.onClose = { [unowned self] in windowClosed() }
        quickLook.onPeek = { [unowned self] in peek($0) }
        quickLook.openSettings = { [unowned self] in showSettings(nil) }
        quickLook.quit = { NSApp.terminate(nil) }
        NSApp.servicesProvider = self
        updater = Updater(viewer: viewer)
        NSApp.mainMenu = makeMenu()
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let viewer = self?.viewer, event.window === viewer.window else { return event }
            return viewer.handleKey(event) ? nil : event
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        quickLook.start()
        // Started with the Mac, it waits out of sight.
        let event = NSAppleEventManager.shared().currentAppleEvent
        let atLogin =
            event?.paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue
            == OSType(keyAELaunchedAsLogInItem)
        if quickLook.isOn && requested == nil && !opened
            && (atLogin || CommandLine.arguments.contains("--background"))
        {
            NSApp.setActivationPolicy(.accessory)
            return
        }
        if let url = requested { viewer.open(url) }
        show(nil)
        updater.checkSoon()
    }

    /// Files opened from Finder.
    func application(_ application: NSApplication, open urls: [URL]) {
        requested = nil
        // This may come before the app has finished launching.
        opened = true
        if let url = urls.first { show(url) }
    }

    /// From the Services menu, which Finder also has on a right click.
    @objc func openInPeriscope(
        _ board: NSPasteboard, userData: String, error: AutoreleasingUnsafeMutablePointer<NSString>
    ) {
        if let url = NSURL(from: board) as URL? { show(url) }
    }

    /// The Dock icon, or opening the app again while it runs without a window.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows { show(nil) }
        return false
    }

    /// Brings up the window as any app has it.
    private func show(_ url: URL?) {
        endPeek(returning: false)
        NSApp.setActivationPolicy(.regular)
        if let url { viewer.open(url) }
        viewer.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        if let window = viewer.window { DiskAccess.askOnce(in: window) }
    }

    // MARK: Standing in for Quick Look

    /// What was on screen before a peek, to go back to.
    private var beforePeek: URL?

    private func peek(_ url: URL) {
        guard viewer.window?.attachedSheet == nil else { return }
        if viewer.window?.isVisible == true && !viewer.peeking {
            beforePeek = viewer.current ?? viewer.directory
        }
        viewer.peeking = true
        viewer.open(url)
        viewer.window?.collectionBehavior.insert(.moveToActiveSpace)
        viewer.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        viewer.window?.makeKeyAndOrderFront(nil)
    }

    private func endPeek(returning: Bool) {
        guard viewer.peeking else { return }
        viewer.peeking = false
        viewer.window?.collectionBehavior.remove(.moveToActiveSpace)
        let before = beforePeek
        beforePeek = nil
        if !returning { return }
        if let before {
            viewer.open(before)
        } else {
            viewer.window?.orderOut(nil)
            viewer.rest()
        }
        QuickLook.returnToFinder()
    }

    /// With the window gone the app stays only for Quick Look, out of the Dock.
    private func windowClosed() {
        viewer.peeking = false
        beforePeek = nil
        // Not while the window is still closing.
        DispatchQueue.main.async { [self] in
            if quickLook.isOn, viewer.window?.isVisible != true,
                settingsWindow?.window?.isVisible != true
            {
                NSApp.setActivationPolicy(.accessory)
            }
        }
    }

    @objc func showSettings(_ sender: Any?) {
        if settingsWindow == nil {
            settingsWindow = SettingsWindow(quickLook: quickLook, updater: updater, viewer: viewer)
        }
        settingsWindow?.present()
    }

    @objc func toggleQuickLook(_ sender: Any?) {
        quickLook.set(!quickLook.isOn)
        // The permission it needs is explained there.
        if quickLook.isOn && !quickLook.isWorking { showSettings(sender) }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(toggleQuickLook(_:)) { item.state = quickLook.isOn ? .on : .off }
        return true
    }

    /// Command-Q. While Periscope replaces Quick Look it only leaves the
    /// screen; the menu bar has the way to quit it altogether.
    @objc func quit(_ sender: Any?) {
        guard quickLook.isOn else { return NSApp.terminate(sender) }
        settingsWindow?.close()
        viewer.window?.close()
        windowClosed()
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        viewer.mayClose() ? .terminateNow : .terminateCancel
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !quickLook.isOn
    }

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
        func ours(_ title: String, _ action: Selector, _ key: String = "") -> NSMenuItem {
            let entry = item(title, action, key)
            entry.target = self
            return entry
        }
        func place(
            _ title: String, _ path: String, _ key: String,
            _ modifiers: NSEvent.ModifierFlags = [.command, .shift]
        ) -> NSMenuItem {
            let entry = item(title, #selector(V.goToPlace(_:)), key, modifiers)
            entry.representedObject = path
            return entry
        }
        let services = NSMenuItem(title: "Services", action: nil, keyEquivalent: "")
        services.submenu = NSMenu(title: "Services")
        NSApp.servicesMenu = services.submenu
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
            ours("Settings…", #selector(showSettings(_:)), ","),
            ours("Replace Quick Look", #selector(toggleQuickLook(_:))),
            .separator(),
            services,
            .separator(),
            item("Hide Periscope", #selector(NSApplication.hide(_:)), "h"),
            item(
                "Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h",
                [.command, .option]),
            item("Show All", #selector(NSApplication.unhideAllApplications(_:))),
            .separator(),
            ours("Quit Periscope", #selector(quit(_:)), "q"),
        ])
        menu("File", [
            item("New Folder", #selector(V.newFolder(_:)), "n", [.command, .shift]),
            item("Open…", #selector(V.openDocument(_:)), "o"),
            item("Open in Default App", #selector(V.openInDefault(_:)), "o", [.command, .option]),
            OpenWith.item(for: viewer),
            item("Show in Finder", #selector(V.showInFinder(_:)), "r"),
            item("Export…", #selector(V.exportItem(_:)), "e"),
            item("Edit…", #selector(V.editFile(_:)), "e", [.command, .shift]),
            .separator(),
            item("Get Info", #selector(V.toggleDetails(_:)), "i"),
            item("Rename…", #selector(V.renameItem(_:))),
            item("Duplicate", #selector(V.duplicateItem(_:)), "d"),
            item("Make Alias", #selector(V.makeAlias(_:)), "a", [.command, .control]),
            .separator(),
            item("Move to Trash", #selector(V.moveToTrash(_:)), "\u{8}"),
            item(
                "Delete Immediately…", #selector(V.deleteImmediately(_:)), "\u{8}",
                [.command, .option]),
            .separator(),
            item("Find…", #selector(V.find(_:)), "f"),
            item("Find Next", #selector(V.findNext(_:)), "g"),
            .separator(),
            item("Close", #selector(NSWindow.performClose(_:)), "w"),
        ])
        menu("Edit", [
            item("Undo", Selector(("undo:")), "z"),
            item("Redo", Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            item("Copy", #selector(V.copy(_:)), "c"),
            item("Copy Pathname", #selector(V.copyPath(_:)), "c", [.command, .option]),
            item("Paste", #selector(V.paste(_:)), "v"),
            item("Move Item Here", #selector(V.moveItemHere(_:)), "v", [.command, .option]),
            item("Select All", #selector(NSResponder.selectAll(_:)), "a"),
        ])
        menu("View", [
            item("Fit to Window", #selector(V.fitToWindow(_:)), "9"),
            item("Actual Size", #selector(V.actualSize(_:)), "0"),
            item("Zoom In", #selector(V.zoomIn(_:)), "+"),
            item("Zoom Out", #selector(V.zoomOut(_:)), "-"),
            .separator(),
            item("as Grid", #selector(V.viewAsGrid(_:)), "1"),
            item("as Gallery", #selector(V.viewAsGallery(_:)), "4"),
            item("Slideshow", #selector(V.toggleSlideshow(_:))),
            .separator(),
            sortMenu(),
            .separator(),
            item("Show Thumbnails", #selector(V.toggleStrip(_:))),
            item("Show Hidden Files", #selector(V.toggleHidden(_:)), ".", [.command, .shift]),
            item("Show Source", #selector(V.toggleSource(_:)), "u", [.command, .option]),
            item("Photos and Videos Only", #selector(V.toggleMediaOnly(_:))),
            .separator(),
            item("Rotate Right", #selector(V.rotateRight(_:))),
            item("Rotate Left", #selector(V.rotateLeft(_:))),
            .separator(),
            item("Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ])
        menu("Go", [
            item("Back", #selector(V.goBack(_:)), "["),
            item("Forward", #selector(V.goForward(_:)), "]"),
            item("Enclosing Folder", #selector(V.goUp(_:)), "\u{F700}"),
            item("Open Item", #selector(V.openItem(_:)), "\u{F701}"),
            .separator(),
            item("Previous File", #selector(V.previousItem(_:))),
            item("Next File", #selector(V.nextItem(_:))),
            .separator(),
            place("Documents", "~/Documents", "o"),
            place("Desktop", "~/Desktop", "d"),
            place("Downloads", "~/Downloads", "l", [.command, .option]),
            place("Home", "~", "h"),
            place("Computer", "/", "c"),
            place("iCloud Drive", "~/Library/Mobile Documents/com~apple~CloudDocs", "i"),
            place("Applications", "/Applications", "a"),
            place("Utilities", "/System/Applications/Utilities", "u"),
            .separator(),
            item("Go to Folder…", #selector(V.goToFolder(_:)), "g", [.command, .shift]),
        ])
        menu("Window", [
            item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
            item("Zoom", #selector(NSWindow.performZoom(_:))),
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
