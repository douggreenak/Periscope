import AppKit
import CPeriscope

/// A format a file can be saved in.
struct ExportTarget {
    let id: String
    let name: String
    /// Bytes to download first; zero when everything needed is here.
    let download: Int
}

/// Asks how to export a file, does it in the background, and shows how far it is.
final class Exporter: NSObject {
    private static let formatKey = "exportFormat"
    private static let folderKey = "exportFolder"
    private static let elsewhereKey = "exportElsewhere"

    private unowned let viewer: ViewerController
    private let loader: Loader
    /// The question being asked, for its menus to act on.
    private var question: Question?
    /// A row for each export under way, at the bottom of the window.
    let rows = NSStackView()
    static let rowHeight: CGFloat = 32

    init(viewer: ViewerController, loader: Loader) {
        self.viewer = viewer
        self.loader = loader
        rows.orientation = .vertical
        rows.spacing = 0
        rows.isHidden = true
    }

    // MARK: Asking

    private final class Question {
        let targets: [ExportTarget]
        let here: URL
        var other: URL?
        let formats = NSPopUpButton()
        let folders = NSPopUpButton()
        let note = NSTextField(wrappingLabelWithString: "")
        weak var button: NSButton?

        init(targets: [ExportTarget], here: URL, other: URL?) {
            self.targets = targets
            self.here = here
            self.other = other
        }

        var target: ExportTarget { targets[max(formats.indexOfSelectedItem, 0)] }
        var elsewhere: Bool { other != nil && folders.indexOfSelectedItem == 1 }
        var folder: URL { elsewhere ? other! : here }

        /// Lists the folder being viewed, the other one if there is one, and a
        /// way to choose it.
        func listFolders(elsewhere: Bool) {
            folders.removeAllItems()
            let menu = folders.menu!
            func add(_ title: String, _ url: URL?) {
                // Not by title, as two folders may have the same name.
                let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
                if let url {
                    let icon = NSWorkspace.shared.icon(forFile: url.path)
                    icon.size = NSSize(width: 16, height: 16)
                    item.image = icon
                    item.toolTip = url.path
                }
                menu.addItem(item)
            }
            add("Folder Being Viewed: \(here.lastPathComponent)", here)
            if let other { add(other.lastPathComponent, other) }
            menu.addItem(.separator())
            add("Choose Folder…", nil)
            folders.selectItem(at: elsewhere && other != nil ? 1 : 0)
        }

        func update() {
            let download = target.download
            note.stringValue =
                download > 0
                ? "This needs FFmpeg, which Periscope downloads once: \((download + 999_999) / 1_000_000) MB."
                : ""
            button?.title = download > 0 ? "Download and Export" : "Export"
        }
    }

    func ask(_ url: URL) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let targets = exportTargets(url)
            DispatchQueue.main.async { [self] in
                guard viewer.current == url, viewer.window?.attachedSheet == nil else { return }
                if targets.isEmpty {
                    tell("This file cannot be exported", "It may be missing or empty.")
                } else {
                    ask(url, targets)
                }
            }
        }
    }

    private func ask(_ url: URL, _ targets: [ExportTarget]) {
        guard let window = viewer.window else { return }
        let settings = UserDefaults.standard
        let here = url.deletingLastPathComponent()
        var isFolder: ObjCBool = false
        var other = settings.string(forKey: Self.folderKey).map { URL(fileURLWithPath: $0) }
        if let folder = other,
            !FileManager.default.fileExists(atPath: folder.path, isDirectory: &isFolder)
                || !isFolder.boolValue || folder.path == here.path
        {
            other = nil
        }
        let question = Question(targets: targets, here: here, other: other)
        self.question = question

        for target in targets {
            let item = NSMenuItem(
                title: "\(target.name) (.\(target.id))", action: nil, keyEquivalent: "")
            question.formats.menu!.addItem(item)
        }
        let last = settings.string(forKey: Self.formatKey)
        question.formats.selectItem(at: targets.firstIndex { $0.id == last } ?? 0)
        question.formats.target = self
        question.formats.action = #selector(formatChanged(_:))
        question.listFolders(elsewhere: settings.bool(forKey: Self.elsewhereKey))
        question.folders.target = self
        question.folders.action = #selector(folderChanged(_:))
        question.note.textColor = .secondaryLabelColor
        question.note.font = .systemFont(ofSize: NSFont.smallSystemFontSize)

        let grid = NSGridView(views: [
            [NSTextField(labelWithString: "Format:"), question.formats],
            [NSTextField(labelWithString: "Save in:"), question.folders],
            [NSGridCell.emptyContentView, question.note],
        ])
        grid.column(at: 0).xPlacement = .trailing
        grid.rowAlignment = .firstBaseline
        grid.rowSpacing = 10
        for view in [question.formats, question.folders, question.note] as [NSView] {
            view.widthAnchor.constraint(equalToConstant: 280).isActive = true
        }
        question.note.heightAnchor.constraint(equalToConstant: 30).isActive = true
        grid.frame.size = grid.fittingSize

        let alert = NSAlert()
        alert.messageText = "Export “\(url.lastPathComponent)”"
        alert.informativeText = "The file itself is not changed."
        alert.accessoryView = grid
        question.button = alert.addButton(withTitle: "Export")
        alert.addButton(withTitle: "Cancel")
        question.update()
        alert.beginSheetModal(for: window) { [self] answer in
            self.question = nil
            guard answer == .alertFirstButtonReturn else { return }
            settings.set(question.target.id, forKey: Self.formatKey)
            settings.set(question.elsewhere, forKey: Self.elsewhereKey)
            if question.elsewhere {
                settings.set(question.folder.path, forKey: Self.folderKey)
            }
            run(url, question.target.id, question.folder)
        }
    }

    @objc private func formatChanged(_ sender: Any?) { question?.update() }

    @objc private func folderChanged(_ sender: Any?) {
        guard let question, let sheet = question.folders.window,
            question.folders.indexOfSelectedItem == question.folders.numberOfItems - 1
        else { return }
        let had = question.other != nil
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.directoryURL = question.other ?? question.here
        panel.prompt = "Select"
        panel.message = "Choose where to save exported files."
        panel.beginSheetModal(for: sheet) { response in
            if response == .OK, let folder = panel.url {
                question.other = folder
                question.listFolders(elsewhere: true)
            } else {
                question.listFolders(elsewhere: had)
            }
        }
    }

    // MARK: Exporting

    /// Shared with the export's thread.
    private final class Progress {
        private let lock = NSLock()
        private var fraction = 0.0
        private var stopped = false

        func report(_ value: Double) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            fraction = value
            return !stopped
        }

        func stop() {
            lock.lock()
            stopped = true
            lock.unlock()
        }

        var done: Double {
            lock.lock()
            defer { lock.unlock() }
            return fraction
        }
    }

    /// Browsing goes on meanwhile, and so may other exports.
    private func run(_ url: URL, _ id: String, _ folder: URL) {
        let progress = Progress()
        let row = Row("Exporting \(url.lastPathComponent) to .\(id)")
        row.onButton = {
            progress.stop()
            row.button.isEnabled = false
        }
        show(row)
        let ticker = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { _ in
            row.bar.doubleValue = progress.done
        }
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let result = loader.export(url, id, folder) { progress.report($0) }
            DispatchQueue.main.async { [self] in
                ticker.invalidate()
                switch result {
                case .success(let made):
                    row.finish("Saved \(made.lastPathComponent)")
                    row.onButton = { [weak self] in
                        NSWorkspace.shared.activateFileViewerSelecting([made])
                        self?.remove(row)
                    }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in
                        self?.remove(row)
                    }
                case .failure(let error):
                    remove(row)
                    if error.message != "cancelled" { tell("Could not export", error.message) }
                }
            }
        }
    }

    private func show(_ row: Row) {
        rows.addArrangedSubview(row)
        row.widthAnchor.constraint(equalTo: rows.widthAnchor).isActive = true
        rows.isHidden = false
        rows.superview?.needsLayout = true
    }

    private func remove(_ row: Row) {
        row.removeFromSuperview()
        rows.isHidden = rows.arrangedSubviews.isEmpty
        rows.superview?.needsLayout = true
    }

    private func tell(_ title: String, _ text: String) {
        guard let window = viewer.window else { return }
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        alert.beginSheetModal(for: window)
    }

    /// Asks before closing on exports under way. Returns whether to close now.
    func mayClose() -> Bool {
        if loader.exporting == 0 { return true }
        let alert = NSAlert()
        alert.messageText = "Stop exporting?"
        alert.informativeText = "An export is not finished. Closing Periscope stops it."
        alert.addButton(withTitle: "Keep Open")
        alert.addButton(withTitle: "Stop and Close")
        guard alert.runModal() == .alertSecondButtonReturn else { return false }
        loader.stopExports()
        return true
    }

    /// What is being exported, how far it is, and a button to stop it or, once
    /// done, to find it.
    private final class Row: NSView {
        private let label: NSTextField
        let bar = NSProgressIndicator()
        let button = NSButton(title: "Cancel", target: nil, action: nil)
        var onButton: (() -> Void)?

        init(_ text: String) {
            label = NSTextField(labelWithString: text)
            super.init(frame: .zero)
            label.lineBreakMode = .byTruncatingMiddle
            label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            bar.isIndeterminate = false
            bar.maxValue = 1
            bar.controlSize = .small
            bar.setContentHuggingPriority(.defaultLow, for: .horizontal)
            bar.widthAnchor.constraint(greaterThanOrEqualToConstant: 120).isActive = true
            button.controlSize = .small
            button.bezelStyle = .rounded
            button.target = self
            button.action = #selector(pressed(_:))
            // The arrow keys and space belong to the viewer.
            button.refusesFirstResponder = true
            let stack = NSStackView(views: [label, bar, button])
            stack.spacing = 12
            stack.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
            stack.translatesAutoresizingMaskIntoConstraints = false
            addSubview(stack)
            NSLayoutConstraint.activate([
                stack.leadingAnchor.constraint(equalTo: leadingAnchor),
                stack.trailingAnchor.constraint(equalTo: trailingAnchor),
                stack.centerYAnchor.constraint(equalTo: centerYAnchor),
                heightAnchor.constraint(equalToConstant: Exporter.rowHeight),
            ])
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        func finish(_ text: String) {
            label.stringValue = text
            bar.doubleValue = 1
            button.title = "Show in Finder"
            button.isEnabled = true
        }

        @objc private func pressed(_ sender: Any?) { onButton?() }
    }
}
