import AVKit
import AppKit

/// Folders gone through, for Back and Forward.
struct Places {
    struct Place: Equatable {
        /// The file that was on screen or highlighted, or an empty folder.
        let url: URL
        let folder: URL
        let grid: Bool
    }
    var back: [Place] = []
    var forward: [Place] = []
}

/// Finder's commands on files, with Finder's keys. See also the menus in main.swift.
extension ViewerController {
    /// What a command acts on: everything highlighted in the grid, or else the
    /// file on screen.
    var chosen: [URL] {
        if grid.isHidden { return current.map { [$0] } ?? [] }
        return grid.selection.filter(files.indices.contains).map { files[$0] }
    }

    private func tell(_ error: Error) {
        guard let window else { return }
        let alert = NSAlert(error: error)
        if window.attachedSheet == nil {
            alert.beginSheetModal(for: window)
        } else {
            alert.runModal()
        }
    }

    // MARK: Changing files

    /// Does work on files away from the main thread, then shows the outcome.
    /// `work` returns what it made or moved: from where, if anywhere, and to where.
    private func change(
        _ name: String, _ work: @escaping (inout [(from: URL?, to: URL)]) throws -> Void
    ) {
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            var done: [(from: URL?, to: URL)] = []
            var failure: Error?
            do { try work(&done) } catch { failure = error }
            DispatchQueue.main.async {
                guard let self else { return }
                // What was done before something went wrong can still be undone.
                if !done.isEmpty { self.undoable(name, done) }
                self.refresh(keep: done.first?.to)
                if let failure { self.tell(failure) }
            }
        }
    }

    private func undoable(_ name: String, _ done: [(from: URL?, to: URL)]) {
        guard let undo = window?.undoManager else { return }
        undo.registerUndo(withTarget: self) { viewer in
            viewer.change(name) { undone in
                for (from, to) in done.reversed() {
                    if let from {
                        // Refuses to replace a file that has come since.
                        try FileManager.default.moveItem(at: to, to: from)
                        undone.append((to, from))
                    } else {
                        // Undoing a copy leaves it in the Trash, to be safe.
                        var trash: NSURL?
                        try FileManager.default.trashItem(at: to, resultingItemURL: &trash)
                        if let trash = trash as URL? { undone.append((to, trash)) }
                    }
                }
            }
        }
        undo.setActionName(name)
    }

    /// A name nothing has yet, numbered as Finder does.
    private static func free(_ url: URL, suffix: String = "") -> URL {
        let folder = url.deletingLastPathComponent()
        var isFolder: ObjCBool = false
        FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder)
        let ext = isFolder.boolValue ? "" : url.pathExtension
        let stem = ext.isEmpty ? url.lastPathComponent : url.deletingPathExtension().lastPathComponent
        var number = 1
        while true {
            let name = stem + suffix + (number > 1 ? " \(number)" : "") + (ext.isEmpty ? "" : ".\(ext)")
            let candidate = folder.appendingPathComponent(name)
            // Also not a broken link, which fileExists would pass over.
            if (try? FileManager.default.attributesOfItem(atPath: candidate.path)) == nil {
                return candidate
            }
            number += 1
        }
    }

    @objc func moveToTrash(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty else { return }
        stopVideo()
        change("Move to Trash") { done in
            for url in urls {
                var trash: NSURL?
                try FileManager.default.trashItem(at: url, resultingItemURL: &trash)
                if let trash = trash as URL? { done.append((url, trash)) }
            }
        }
    }

    @objc func deleteImmediately(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty, let window else { return }
        let alert = NSAlert()
        alert.alertStyle = .critical
        alert.messageText =
            urls.count == 1
            ? "Delete “\(urls[0].lastPathComponent)” immediately?"
            : "Delete \(urls.count) items immediately?"
        alert.informativeText = "This cannot be undone."
        alert.addButton(withTitle: "Delete").hasDestructiveAction = true
        alert.addButton(withTitle: "Cancel")
        // Return must not delete.
        alert.buttons[0].keyEquivalent = ""
        alert.beginSheetModal(for: window) { [weak self] answer in
            guard answer == .alertFirstButtonReturn else { return }
            self?.stopVideo()
            self?.change("Delete") { _ in
                for url in urls { try FileManager.default.removeItem(at: url) }
            }
        }
    }

    @objc func duplicateItem(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty else { return }
        change("Duplicate") { done in
            for url in urls {
                let target = Self.free(url, suffix: " copy")
                try FileManager.default.copyItem(at: url, to: target)
                done.append((nil, target))
            }
        }
    }

    @objc func copy(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects(urls as [NSURL])
    }

    @objc func copyPath(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(
            urls.map(\.path).joined(separator: "\n"), forType: .string)
    }

    private var copied: [URL] {
        let only: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        let found = NSPasteboard.general.readObjects(forClasses: [NSURL.self], options: only)
        return (found as? [URL])?.map(\.standardizedFileURL) ?? []
    }

    @objc func paste(_ sender: Any?) { put(copied, move: false) }
    @objc func moveItemHere(_ sender: Any?) { put(copied, move: true) }

    private func put(_ urls: [URL], move: Bool) {
        guard let folder = directory?.standardizedFileURL, !urls.isEmpty else { return }
        change(move ? "Move" : "Paste") { done in
            for url in urls {
                let same = url.deletingLastPathComponent().standardizedFileURL.path == folder.path
                if move && same { continue }
                // A folder cannot go inside itself.
                if (folder.path + "/").hasPrefix(url.path + "/") {
                    throw CocoaError(
                        .fileWriteInvalidFileName,
                        userInfo: [
                            NSLocalizedDescriptionKey:
                                "“\(url.lastPathComponent)” cannot be put inside itself."
                        ])
                }
                let plain = folder.appendingPathComponent(url.lastPathComponent)
                let taken = (try? FileManager.default.attributesOfItem(atPath: plain.path)) != nil
                // Named after the source, whose kind says if dots are an extension.
                var target = plain
                if taken { target = Self.free(plain, suffix: same ? " copy" : "") }
                if move {
                    try FileManager.default.moveItem(at: url, to: target)
                    done.append((url, target))
                } else {
                    try FileManager.default.copyItem(at: url, to: target)
                    done.append((nil, target))
                }
            }
        }
    }

    @objc func newFolder(_ sender: Any?) {
        guard let directory else { return }
        change("New Folder") { [weak self] done in
            let target = Self.free(directory.appendingPathComponent("untitled folder"))
            try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
            done.append((nil, target))
            // Finder has the name ready to type over.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self?.rename(target) }
        }
    }

    @objc func makeAlias(_ sender: Any?) {
        let urls = chosen
        guard !urls.isEmpty else { return }
        change("Make Alias") { done in
            for url in urls {
                let target = Self.free(url, suffix: " alias")
                let mark = try url.bookmarkData(options: .suitableForBookmarkFile)
                try URL.writeBookmarkData(mark, to: target)
                done.append((nil, target))
            }
        }
    }

    @objc func renameItem(_ sender: Any?) {
        selectFromGrid()
        if let url = current { rename(url) }
    }

    private func rename(_ url: URL) {
        guard let window, window.attachedSheet == nil else { return }
        // Only the name is edited: losing the extension by accident would
        // leave a file that nothing recognises.
        // A folder's dots are part of its name.
        let ext = Kind.of(url) == .folder ? "" : url.pathExtension
        let old = ext.isEmpty ? url.lastPathComponent : url.deletingPathExtension().lastPathComponent
        ask(
            "Rename", ext.isEmpty ? "" : "The extension .\(ext) is kept.", button: "Rename", text: old
        ) { [weak self] name in
            guard name != old, !name.contains("/") else { return }
            var target = url.deletingLastPathComponent().appendingPathComponent(name)
            if !ext.isEmpty { target = target.appendingPathExtension(ext) }
            self?.stopVideo()
            self?.change("Rename") { done in
                // Refuses to replace another file.
                try FileManager.default.moveItem(at: url, to: target)
                done.append((url, target))
            }
        }
    }

    /// A question answered with a line of text.
    private func ask(
        _ title: String, _ note: String, button: String, text: String,
        _ then: @escaping (String) -> Void
    ) {
        guard let window, window.attachedSheet == nil else { return }
        let field = NSTextField(string: text)
        field.frame = NSRect(x: 0, y: 0, width: 300, height: 24)
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = note
        alert.accessoryView = field
        alert.addButton(withTitle: button)
        alert.addButton(withTitle: "Cancel")
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { response in
            let answer = field.stringValue.trimmingCharacters(in: .whitespaces)
            if response == .alertFirstButtonReturn, !answer.isEmpty { then(answer) }
        }
    }

    // MARK: Opening elsewhere

    /// The app a file opens in: the default one or, where that is Periscope,
    /// the one that was before it.
    static func usualApp(for url: URL) -> URL? {
        let ours = Bundle.main.bundleURL.standardizedFileURL
        if let app = NSWorkspace.shared.urlForApplication(toOpen: url),
            app.standardizedFileURL != ours
        {
            return app
        }
        if let before = DefaultApps.before(url.pathExtension.lowercased()) { return before }
        return NSWorkspace.shared.urlsForApplications(toOpen: url)
            .first { $0.standardizedFileURL != ours }
    }

    @objc func openInDefault(_ sender: Any?) {
        let urls = chosen
        guard let first = urls.first else { return }
        guard let app = Self.usualApp(for: first) else {
            NSSound.beep()
            return
        }
        playerView.player?.pause()
        NSWorkspace.shared.open(
            urls, withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration()
        ) { [weak self] _, error in
            if let error { DispatchQueue.main.async { self?.tell(error) } }
        }
    }

    /// Command-Down: into a folder, onto the screen from the grid, and from
    /// there into the program the file belongs to.
    @objc func openItem(_ sender: Any?) {
        guard let url = chosen.first else { return }
        if Kind.of(url) == .folder {
            open(url)
        } else if !grid.isHidden, let index = grid.selected {
            leaveGrid(index)
        } else {
            openInDefault(sender)
        }
    }

    @objc func showInFinder(_ sender: Any?) {
        let urls = chosen
        if !urls.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(urls) }
    }

    // MARK: Going places

    var place: Places.Place? {
        guard let directory else { return nil }
        return .init(url: chosen.first ?? directory, folder: directory, grid: !grid.isHidden)
    }

    private func go(to place: Places.Place) {
        // Named by its folder, so that a highlighted folder is not gone into.
        open(place.folder, remember: false)
        select(place.url)
        if !place.grid && !grid.isHidden { leaveGrid(index) }
    }

    func select(_ url: URL) {
        let path = url.standardizedFileURL.path
        guard let at = files.firstIndex(where: { $0.standardizedFileURL.path == path }) else { return }
        index = at
        strip.select(at)
        grid.select(at)
        updateTitle()
    }

    @objc func goBack(_ sender: Any?) {
        guard let to = places.back.popLast() else { return }
        if let place { places.forward.append(place) }
        go(to: to)
    }

    @objc func goForward(_ sender: Any?) {
        guard let to = places.forward.popLast() else { return }
        if let place { places.back.append(place) }
        go(to: to)
    }

    /// Goes to one of Finder's usual folders, held by the menu item.
    @objc func goToPlace(_ sender: NSMenuItem) {
        if let path = sender.representedObject as? String {
            open(URL(fileURLWithPath: (path as NSString).expandingTildeInPath))
        }
    }

    @objc func goToFolder(_ sender: Any?) {
        ask("Go to Folder", "Type the path of a folder or file.", button: "Go",
            text: (directory?.path as NSString?)?.abbreviatingWithTildeInPath ?? "~"
        ) { [weak self] path in
            let full = (path as NSString).expandingTildeInPath
            self?.open(URL(fileURLWithPath: full).standardizedFileURL)
        }
    }

    @objc func find(_ sender: Any?) {
        guard !files.isEmpty else { return }
        ask("Find in This Folder", "Goes to the next file with this in its name.", button: "Find",
            text: sought
        ) { [weak self] text in
            self?.sought = text
            self?.findNext(nil)
        }
    }

    @objc func findNext(_ sender: Any?) {
        guard !sought.isEmpty, !files.isEmpty else { return }
        let from = grid.isHidden ? index : grid.selected ?? index
        let order = (1...files.count).map { (from + $0) % files.count }
        guard
            let at = order.first(where: {
                files[$0].lastPathComponent.localizedCaseInsensitiveContains(sought)
            })
        else {
            NSSound.beep()
            return
        }
        if grid.isHidden { go(to: at) } else { select(files[at]) }
    }

    @objc func toggleHidden(_ sender: Any?) {
        let show = !UserDefaults.standard.bool(forKey: "hiddenFiles")
        UserDefaults.standard.set(show, forKey: "hiddenFiles")
        showHidden(show)
        refresh()
    }

    @objc func viewAsGrid(_ sender: Any?) { if grid.isHidden { enterGrid() } }
    @objc func viewAsGallery(_ sender: Any?) { if !grid.isHidden { toggleGrid(sender) } }

    // MARK: The menu of a right click

    func contextMenu() -> NSMenu? {
        guard current != nil else { return folderMenu() }
        let many = chosen.count > 1
        let menu = NSMenu()
        func add(_ title: String, _ action: Selector, _ key: String = "",
            _ modifiers: NSEvent.ModifierFlags = .command
        ) {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers
            item.target = self
            menu.addItem(item)
        }
        if !grid.isHidden { add("Open", #selector(openItem(_:)), "\u{F701}") }
        add("Open in Default App", #selector(openInDefault(_:)), "o", [.command, .option])
        menu.addItem(OpenWith.item(for: self))
        add("Show in Finder", #selector(showInFinder(_:)), "r")
        menu.addItem(.separator())
        if !many { add("Export…", #selector(exportItem(_:)), "e") }
        if #available(macOS 13.0, *) {
            menu.addItem(
                NSSharingServicePicker(items: chosen as [NSURL]).standardShareMenuItem)
        }
        menu.addItem(.separator())
        add("Copy", #selector(copy(_:)), "c")
        add("Copy Pathname", #selector(copyPath(_:)), "c", [.command, .option])
        add("Paste", #selector(paste(_:)), "v")
        add("Duplicate", #selector(duplicateItem(_:)), "d")
        add("Make Alias", #selector(makeAlias(_:)), "a", [.command, .control])
        if !many { add("Rename…", #selector(renameItem(_:))) }
        add("New Folder", #selector(newFolder(_:)), "n", [.command, .shift])
        menu.addItem(.separator())
        add("Get Info", #selector(toggleDetails(_:)), "i")
        menu.addItem(.separator())
        add("Move to Trash", #selector(moveToTrash(_:)), "\u{8}")
        return menu
    }

    /// Where no file is: what can be done with the folder.
    func folderMenu() -> NSMenu? {
        let menu = NSMenu()
        func add(_ title: String, _ action: Selector, _ key: String = "",
            _ modifiers: NSEvent.ModifierFlags = .command
        ) {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers
            item.target = self
            menu.addItem(item)
        }
        add("Open…", #selector(openDocument(_:)), "o")
        if directory == nil { return menu }
        menu.addItem(.separator())
        add("Paste", #selector(paste(_:)), "v")
        add("New Folder", #selector(newFolder(_:)), "n", [.command, .shift])
        menu.addItem(.separator())
        add("Enclosing Folder", #selector(goUp(_:)), "\u{F700}")
        add("Photos and Videos Only", #selector(toggleMediaOnly(_:)))
        add("Show Hidden Files", #selector(toggleHidden(_:)), ".", [.command, .shift])
        return menu
    }

    /// Whether a file command makes sense now.
    func allows(_ item: NSMenuItem) -> Bool? {
        switch item.action {
        case #selector(paste(_:)), #selector(moveItemHere(_:)):
            return directory != nil && !copied.isEmpty
        case #selector(newFolder(_:)), #selector(goUp(_:)): return directory != nil
        case #selector(goBack(_:)): return !places.back.isEmpty
        case #selector(goForward(_:)): return !places.forward.isEmpty
        case #selector(goToPlace(_:)), #selector(goToFolder(_:)): return true
        case #selector(findNext(_:)): return !sought.isEmpty && !files.isEmpty
        case #selector(toggleHidden(_:)):
            item.state = UserDefaults.standard.bool(forKey: "hiddenFiles") ? .on : .off
            return true
        case #selector(toggleStrip(_:)):
            item.state = UserDefaults.standard.bool(forKey: "thumbnails") ? .on : .off
            return true
        case #selector(toggleDetails(_:)):
            item.state = details.isHidden ? .off : .on
            return current != nil
        case #selector(viewAsGrid(_:)):
            item.state = grid.isHidden ? .off : .on
            return !files.isEmpty
        case #selector(viewAsGallery(_:)):
            item.state = grid.isHidden && current != nil ? .on : .off
            return !files.isEmpty
        default: return nil
        }
    }
}

/// The menu of other apps that open the current file, filled as it opens.
final class OpenWith: NSObject, NSMenuDelegate {
    private unowned let viewer: ViewerController
    private static let key = "openWith"

    private init(_ viewer: ViewerController) { self.viewer = viewer }

    static func item(for viewer: ViewerController) -> NSMenuItem {
        let holder = NSMenuItem(title: "Open With", action: nil, keyEquivalent: "")
        let submenu = NSMenu(title: "Open With")
        let filler = OpenWith(viewer)
        submenu.delegate = filler
        // A menu does not keep its delegate.
        holder.representedObject = filler
        holder.submenu = submenu
        return holder
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let url = viewer.chosen.first else { return }
        let apps = NSWorkspace.shared.urlsForApplications(toOpen: url)
            .filter { $0.standardizedFileURL != Bundle.main.bundleURL.standardizedFileURL }
        for app in apps.prefix(20) {
            let name = FileManager.default.displayName(atPath: app.path)
            let item = NSMenuItem(title: name, action: #selector(open(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = app
            let icon = NSWorkspace.shared.icon(forFile: app.path)
            icon.size = NSSize(width: 16, height: 16)
            item.image = icon
            menu.addItem(item)
        }
    }

    @objc private func open(_ item: NSMenuItem) {
        guard let app = item.representedObject as? URL else { return }
        NSWorkspace.shared.open(
            viewer.chosen, withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration())
    }
}
