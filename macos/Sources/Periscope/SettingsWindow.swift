import AppKit

/// Periscope's settings: a page of switches, and one of file types.
final class SettingsWindow: NSWindowController {
    private let tabs = Tabs()
    private let types: TypesPage

    init(quickLook: QuickLook, updater: Updater, viewer: ViewerController) {
        let tabs = tabs, types = TypesPage()
        self.types = types
        tabs.tabStyle = .toolbar
        func add(_ page: NSViewController, _ title: String, _ symbol: String) {
            page.title = title
            let item = NSTabViewItem(viewController: page)
            item.label = title
            item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)
            tabs.addTabViewItem(item)
        }
        add(GeneralPage(quickLook, updater, viewer), "General", "gearshape")
        add(types, "Default App", "doc.badge.gearshape")
        let window = NSWindow(contentViewController: tabs)
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        super.init(window: window)
        window.center()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func present() {
        showWindow(nil)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

/// Keeps the window the size of the page on show.
private final class Tabs: NSTabViewController {
    override func tabView(_ tabView: NSTabView, didSelect item: NSTabViewItem?) {
        super.tabView(tabView, didSelect: item)
        fit()
    }

    override func preferredContentSizeDidChange(for page: NSViewController) {
        super.preferredContentSizeDidChange(for: page)
        fit()
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        fit()
    }

    private func fit() {
        guard let window = view.window, tabViewItems.indices.contains(selectedTabViewItemIndex),
            let size = tabViewItems[selectedTabViewItemIndex].viewController?.preferredContentSize,
            size.height > 0
        else { return }
        // Without the title and tabs, which the content reaches under.
        let shown = window.contentLayoutRect.size
        var frame = window.frame
        frame.size.width += size.width - shown.width
        frame.size.height += size.height - shown.height
        // The top stays where it is.
        frame.origin.y -= size.height - shown.height
        if frame != window.frame { window.setFrame(frame, display: true) }
    }
}

private func note(_ text: String) -> NSTextField {
    let label = NSTextField(wrappingLabelWithString: text)
    label.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
    label.textColor = .secondaryLabelColor
    label.preferredMaxLayoutWidth = 420
    return label
}

private final class GeneralPage: NSViewController {
    private let quickLook: QuickLook
    private let updater: Updater
    private let viewer: ViewerController
    private let replace = NSSwitch()
    private let replaceState = note("")
    private let allowKeys = NSButton(title: "Allow in System Settings…", target: nil, action: nil)
    private let diskState = NSTextField(labelWithString: "")
    private let updates = NSButton(checkboxWithTitle: "Look for updates once a day", target: nil, action: nil)
    private let hidden = NSButton(checkboxWithTitle: "Show hidden files", target: nil, action: nil)
    private let media = NSButton(checkboxWithTitle: "Show photos and videos only", target: nil, action: nil)
    private var ticker: Timer?

    init(_ quickLook: QuickLook, _ updater: Updater, _ viewer: ViewerController) {
        (self.quickLook, self.updater, self.viewer) = (quickLook, updater, viewer)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func loadView() {
        func heading(_ text: String) -> NSTextField {
            let label = NSTextField(labelWithString: text)
            label.font = .boldSystemFont(ofSize: NSFont.systemFontSize)
            return label
        }
        func act(_ control: NSControl, _ action: Selector) {
            control.target = self
            control.action = action
        }
        act(replace, #selector(toggleReplace(_:)))
        replace.setAccessibilityLabel("Replace Quick Look")
        act(allowKeys, #selector(allow(_:)))
        act(updates, #selector(toggleUpdates(_:)))
        act(hidden, #selector(toggleHidden(_:)))
        act(media, #selector(toggleMedia(_:)))
        let disk = NSButton(title: "Open System Settings…", target: self, action: #selector(openDisk(_:)))

        let title = NSStackView(views: [heading("Replace Quick Look"), NSView(), replace])
        let diskRow = NSStackView(views: [diskState, NSView(), disk])
        let line = NSBox()
        line.boxType = .separator
        let line2 = NSBox()
        line2.boxType = .separator
        let all = NSStackView(views: [
            title,
            note(
                "Space in Finder opens the file in Periscope; Space or Esc closes it again. Periscope then starts with your Mac and stays in the menu bar."
            ),
            replaceState, allowKeys, line,
            heading("Full Disk Access"),
            note("Lets Periscope go through all folders without macOS asking about each."),
            diskRow, line2, hidden, media, updates,
        ])
        all.orientation = .vertical
        all.alignment = .leading
        all.spacing = 10
        all.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        all.widthAnchor.constraint(equalToConstant: 480).isActive = true
        for wide in [title, diskRow, line, line2] as [NSView] {
            wide.widthAnchor.constraint(equalToConstant: 432).isActive = true
        }
        view = all
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        update()
        // Permissions change in System Settings, without word of it here.
        ticker = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            self?.update()
        }
    }

    override func viewDidDisappear() {
        super.viewDidDisappear()
        ticker?.invalidate()
        ticker = nil
    }

    private func update() {
        replace.state = quickLook.isOn ? .on : .off
        let blocked = quickLook.isOn && !quickLook.isWorking
        replaceState.isHidden = !blocked
        allowKeys.isHidden = !blocked
        replaceState.stringValue =
            "Not working yet: macOS must let Periscope see the Space key. Turn on Periscope under Privacy & Security, Accessibility."
        diskState.stringValue = DiskAccess.granted ? "✓ Allowed" : "Not allowed"
        updates.state = updater.automatic ? .on : .off
        hidden.state = UserDefaults.standard.bool(forKey: "hiddenFiles") ? .on : .off
        media.state = viewer.mediaOnly ? .on : .off
        // The window follows as lines come and go.
        let size = view.fittingSize
        if preferredContentSize != size { preferredContentSize = size }
    }

    @objc private func toggleReplace(_ sender: Any?) {
        quickLook.set(replace.state == .on)
        update()
    }
    @objc private func allow(_ sender: Any?) { QuickLook.openAccessibility() }
    @objc private func openDisk(_ sender: Any?) { DiskAccess.openSettings() }
    @objc private func toggleUpdates(_ sender: Any?) { updater.toggleAutomatic(sender) }
    @objc private func toggleHidden(_ sender: Any?) { viewer.toggleHidden(sender) }
    @objc private func toggleMedia(_ sender: Any?) { viewer.toggleMediaOnly(sender) }
}

/// The types of file in their groups, each with a tick if Periscope opens it.
private final class TypesPage: NSViewController, NSOutlineViewDataSource, NSOutlineViewDelegate {
    private final class Group {
        let name: String
        let types: [Entry]
        init(_ name: String, _ types: [Entry]) { (self.name, self.types) = (name, types) }
    }
    private final class Entry {
        let ext: String
        var app = ""
        var ours = false
        init(_ ext: String) { self.ext = ext }
    }

    private let groups = typeGroups().map { Group($0.name, $0.types.map(Entry.init)) }
    private let outline = NSOutlineView()
    private let message = note("")
    private var busy = false

    override func loadView() {
        for (id, title, width) in [("type", "Open with Periscope", 230.0), ("app", "Opens in", 170.0)] {
            let column = NSTableColumn(identifier: .init(id))
            column.title = title
            column.width = width
            outline.addTableColumn(column)
        }
        outline.outlineTableColumn = outline.tableColumns[0]
        outline.dataSource = self
        outline.delegate = self
        outline.rowHeight = 22
        outline.usesAlternatingRowBackgroundColors = true
        let scroll = NSScrollView()
        scroll.documentView = outline
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
        let all = NSStackView(views: [
            note(
                "Tick a kind of file, or open it up and tick single types, to have them open in Periscope. Taking the tick away gives them back to the app they opened in before."
            ), scroll, message,
        ])
        all.orientation = .vertical
        all.alignment = .leading
        all.spacing = 10
        all.edgeInsets = NSEdgeInsets(top: 16, left: 20, bottom: 16, right: 20)
        all.widthAnchor.constraint(equalToConstant: 480).isActive = true
        scroll.widthAnchor.constraint(equalToConstant: 440).isActive = true
        scroll.heightAnchor.constraint(equalToConstant: 380).isActive = true
        message.heightAnchor.constraint(equalToConstant: 30).isActive = true
        view = all
        preferredContentSize = all.fittingSize
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        look()
    }

    /// Asks macOS about every type, away from the main thread.
    private func look() {
        let entries = groups.flatMap(\.types)
        DispatchQueue.global(qos: .userInitiated).async {
            let found = entries.map { entry -> (Bool, String) in
                let app = DefaultApps.current(entry.ext)
                let name = app.map { FileManager.default.displayName(atPath: $0.path) } ?? ""
                return (DefaultApps.isOurs(app), name)
            }
            DispatchQueue.main.async { [weak self] in
                for (entry, (ours, app)) in zip(entries, found) {
                    (entry.ours, entry.app) = (ours, app)
                }
                guard let self else { return }
                let rows = IndexSet(integersIn: 0..<self.outline.numberOfRows)
                self.outline.reloadData(forRowIndexes: rows, columnIndexes: IndexSet([0, 1]))
            }
        }
    }

    func outlineView(_ view: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        (item as? Group)?.types.count ?? (item == nil ? groups.count : 0)
    }

    func outlineView(_ view: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        (item as? Group)?.types[index] ?? groups[index]
    }

    func outlineView(_ view: NSOutlineView, isItemExpandable item: Any) -> Bool { item is Group }

    func outlineView(_ view: NSOutlineView, viewFor column: NSTableColumn?, item: Any) -> NSView? {
        if column?.identifier.rawValue == "app" {
            var text = (item as? Entry)?.app ?? ""
            if let group = item as? Group {
                let ours = group.types.filter(\.ours).count
                text = ours == 0 ? "" : "\(ours) of \(group.types.count)"
            }
            let label = NSTextField(labelWithString: text)
            label.textColor = .secondaryLabelColor
            label.lineBreakMode = .byTruncatingTail
            return label
        }
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(ticked(_:)))
        box.isEnabled = !busy
        if let group = item as? Group {
            box.title = group.name
            box.font = .boldSystemFont(ofSize: NSFont.systemFontSize)
            let ours = group.types.filter(\.ours).count
            box.allowsMixedState = true
            box.state = ours == 0 ? .off : ours == group.types.count ? .on : .mixed
        } else if let entry = item as? Entry {
            box.title = "." + entry.ext
            box.state = entry.ours ? .on : .off
        }
        return box
    }

    @objc private func ticked(_ sender: NSButton) {
        let item = outline.item(atRow: outline.row(for: sender))
        if let group = item as? Group {
            let types = group.types.map(\.ext)
            let ours = group.types.filter(\.ours).count
            guard ours > 0, ours < types.count, let window = view.window else {
                return change(types, toUs: ours == 0)
            }
            // Partly ours: either way may be meant.
            let alert = NSAlert()
            alert.messageText = "\(group.name): \(ours) of \(types.count) open in Periscope"
            alert.informativeText = "macOS asks you to confirm each type that changes."
            alert.addButton(withTitle: "Open the Rest in Periscope")
            alert.addButton(withTitle: "Give Them All Back")
            alert.addButton(withTitle: "Cancel")
            alert.beginSheetModal(for: window) { [weak self] answer in
                switch answer {
                case .alertFirstButtonReturn: self?.change(types, toUs: true)
                case .alertSecondButtonReturn: self?.change(types, toUs: false)
                default: self?.outline.reloadData()
                }
            }
        } else if let entry = item as? Entry {
            change([entry.ext], toUs: !entry.ours)
        }
    }

    private func change(_ types: [String], toUs: Bool) {
        busy = true
        outline.reloadData()
        Task { @MainActor in
            let (refused, stuck) = await DefaultApps.set(types, toUs: toUs) { at in
                message.stringValue =
                    types.count == 1
                    ? "macOS asks you to confirm."
                    : "macOS asks you to confirm each type: \(at) of \(types.count). Keeping the other app stops here."
            }
            busy = false
            if let refused {
                message.stringValue = "Stopped at .\(refused), which was not changed."
            } else if !stuck.isEmpty {
                message.stringValue =
                    "No other app opens " + stuck.prefix(8).map { "." + $0 }.joined(separator: ", ")
                    + (stuck.count > 8 ? " and others." : ".")
            } else {
                message.stringValue = ""
            }
            outline.reloadData()
            look()
        }
    }
}
