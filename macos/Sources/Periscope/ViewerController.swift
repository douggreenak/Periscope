import AVKit
import AppKit
import UniformTypeIdentifiers

final class ViewerController: NSWindowController, NSToolbarDelegate, NSMenuItemValidation {
    private let loader: Loader
    private let pictureView = PictureView()
    private let strip: Strip
    private let details = DetailsView()
    private let content = ContentView()
    /// Which change of picture the full-quality version has arrived for.
    private var sharp = 0
    private let playerView = AVPlayerView()
    private let message = NSTextField(wrappingLabelWithString: "")
    private var files: [URL] = []
    private var index = 0
    /// 1 after moving forwards, -1 after moving back.
    private var direction = 1
    /// Bumped on every change of picture, so late results are dropped.
    private var generation = 0
    private var statusObservation: NSKeyValueObservation?
    private let queue = DispatchQueue(label: "decode", qos: .userInitiated, attributes: .concurrent)

    init(loader: Loader) {
        self.loader = loader
        strip = Strip(loader: loader)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.collectionBehavior = .fullScreenPrimary
        window.minSize = NSSize(width: 400, height: 300)
        window.center()
        window.setFrameAutosaveName("Viewer")
        super.init(window: window)

        content.onDrop = { [weak self] in self?.open($0) }
        message.alignment = .center
        message.textColor = .secondaryLabelColor
        message.font = .systemFont(ofSize: 15)
        playerView.controlsStyle = .floating
        content.fill = [pictureView, playerView]
        content.strip = strip
        content.details = details
        for view in [pictureView, playerView, strip, details] as [NSView] {
            content.addSubview(view)
        }
        details.isHidden = true
        strip.onChoose = { [weak self] in self?.go(to: $0) }
        message.translatesAutoresizingMaskIntoConstraints = false
        content.addSubview(message)
        NSLayoutConstraint.activate([
            message.centerXAnchor.constraint(equalTo: content.centerXAnchor),
            message.centerYAnchor.constraint(equalTo: content.centerYAnchor),
            message.widthAnchor.constraint(lessThanOrEqualTo: content.widthAnchor, constant: -40),
        ])
        window.contentView = content

        let toolbar = NSToolbar(identifier: "viewer")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        showMessage("Press ⌘O, or drop a picture, video or folder here.")
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private var current: URL? { files.indices.contains(index) ? files[index] : nil }

    func open(_ url: URL) {
        guard let folder = openFolder(url) else {
            showMessage("Cannot open \(url.lastPathComponent).")
            return
        }
        files = folder.files
        index = folder.index
        strip.setFiles(files)
        show()
    }

    private func showOnly(_ view: NSView) {
        for candidate in [pictureView, playerView, message] as [NSView] {
            candidate.isHidden = candidate !== view
        }
    }

    private func showMessage(_ text: String) {
        message.stringValue = text
        showOnly(message)
        if current == nil {
            window?.title = "Periscope"
            window?.subtitle = ""
        }
    }

    private func show() {
        generation += 1
        let generation = generation
        statusObservation = nil
        playerView.player?.pause()
        playerView.player = nil

        guard let url = current else {
            details.show([])
            pictureView.show(nil)
            showMessage("No pictures left in this folder.")
            return
        }
        window?.title = url.lastPathComponent
        window?.subtitle = "\(index + 1) of \(files.count)"
        prefetch()
        strip.select(index)
        showDetails()

        if Kind.of(url) == .video {
            pictureView.show(nil)
            let item = AVPlayerItem(url: url)
            statusObservation = item.observe(\.status) { [weak self] item, _ in
                guard item.status == .failed else { return }
                DispatchQueue.main.async {
                    guard let self, self.generation == generation else { return }
                    self.showMessage(
                        "macOS cannot play this video format yet.\n\(url.lastPathComponent)")
                }
            }
            playerView.player = AVPlayer(playerItem: item)
            showOnly(playerView)
            playerView.player?.play()
            return
        }

        if !loader.isCached(url) {
            queue.async { [loader] in
                guard let preview = loader.preview(url) else { return }
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.generation == generation, self.sharp != generation
                    else { return }
                    self.showOnly(self.pictureView)
                    self.pictureView.show(preview, preview: true)
                }
            }
        }

        queue.async { [loader] in
            let result = loader.load(url)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation else { return }
                switch result {
                case .success(let picture):
                    self.sharp = generation
                    self.showOnly(self.pictureView)
                    self.pictureView.show(picture.frames[0].image)
                    if ProcessInfo.processInfo.environment["PERISCOPE_TIMING"] != nil {
                        let ms = -launched.timeIntervalSinceNow * 1000
                        FileHandle.standardError.write(
                            Data("picture ready \(Int(ms)) ms after start\n".utf8))
                    }
                    if picture.frames.count > 1 { self.animate(picture, 0, generation) }
                case .failure(let error):
                    self.pictureView.show(nil)
                    self.showMessage(error.message)
                }
            }
        }
    }

    private func animate(_ picture: Picture, _ frame: Int, _ generation: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + picture.frames[frame].delay) {
            [weak self] in
            guard let self, self.generation == generation else { return }
            let next = (frame + 1) % picture.frames.count
            self.pictureView.setFrame(picture.frames[next].image)
            self.animate(picture, next, generation)
        }
    }

    private func prefetch() {
        var wanted: [URL] = []
        let count = files.count
        // Nearest first: the next one, the one just left, then further ahead.
        for distance in [1, -1, 2, 3] where count > 1 {
            let i = ((index + distance * direction) % count + count) % count
            if i != index && Kind.of(files[i]) != .video && !wanted.contains(files[i]) {
                wanted.append(files[i])
            }
        }
        loader.prefetch(wanted)
    }

    private func go(to target: Int) {
        guard !files.isEmpty else { return }
        let wrapped = (target % files.count + files.count) % files.count
        if wrapped != index {
            index = wrapped
            show()
        }
    }

    // MARK: Actions, shared by the menu, toolbar and keyboard.

    @objc func openDocument(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.allowedContentTypes = [.image, .movie, .folder]
        panel.allowsOtherFileTypes = true
        panel.beginSheetModal(for: window!) { [weak self] response in
            if response == .OK, let url = panel.url { self?.open(url) }
        }
    }

    @objc func previousItem(_ sender: Any?) {
        direction = -1
        go(to: index - 1)
    }
    @objc func nextItem(_ sender: Any?) {
        direction = 1
        go(to: index + 1)
    }
    @objc func firstItem(_ sender: Any?) { go(to: 0) }
    @objc func lastItem(_ sender: Any?) { go(to: files.count - 1) }
    @objc func fitToWindow(_ sender: Any?) { pictureView.fit() }
    @objc func actualSize(_ sender: Any?) { pictureView.actualSize() }
    @objc func zoomIn(_ sender: Any?) { pictureView.zoom(by: 1.25) }
    @objc func zoomOut(_ sender: Any?) { pictureView.zoom(by: 0.8) }
    @objc func rotateRight(_ sender: Any?) { pictureView.rotate(clockwise: true) }
    @objc func rotateLeft(_ sender: Any?) { pictureView.rotate(clockwise: false) }

    @objc func moveToTrash(_ sender: Any?) {
        guard let url = current else { return }
        do {
            try FileManager.default.trashItem(at: url, resultingItemURL: nil)
        } catch {
            NSAlert(error: error).beginSheetModal(for: window!)
            return
        }
        files.remove(at: index)
        strip.setFiles(files)
        index = min(index, max(files.count - 1, 0))
        show()
    }

    @objc func toggleStrip(_ sender: Any?) {
        strip.isHidden.toggle()
        content.needsLayout = true
    }

    @objc func toggleDetails(_ sender: Any?) {
        details.isHidden.toggle()
        content.needsLayout = true
        showDetails()
    }

    private func showDetails() {
        guard !details.isHidden, let url = current else { return }
        let generation = generation
        queue.async {
            let rows = fileInfo(url)
            DispatchQueue.main.async { [weak self] in
                if self?.generation == generation { self?.details.show(rows) }
            }
        }
    }

    @objc func copy(_ sender: Any?) {
        guard let url = current else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects([url as NSURL])
    }

    @objc func showInFinder(_ sender: Any?) {
        if let url = current { NSWorkspace.shared.activateFileViewerSelecting([url]) }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        item.action == #selector(openDocument(_:)) || current != nil
    }

    /// Keys without Command; those with it belong to the menu.
    func handleKey(_ event: NSEvent) -> Bool {
        if !event.modifierFlags.intersection([.command, .control, .option]).isEmpty { return false }
        switch event.keyCode {
        case 123, 116, 51: previousItem(nil)  // left, page up, delete
        case 124, 121: nextItem(nil)  // right, page down
        case 115: firstItem(nil)
        case 119: lastItem(nil)
        case 117: moveToTrash(nil)  // forward delete
        case 49:  // space
            if let player = playerView.player {
                player.rate == 0 ? player.play() : player.pause()
            } else {
                nextItem(nil)
            }
        case 53 where window!.styleMask.contains(.fullScreen): window!.toggleFullScreen(nil)
        default:
            switch event.charactersIgnoringModifiers {
            case "+", "=": zoomIn(nil)
            case "-": zoomOut(nil)
            case "0": fitToWindow(nil)
            case "1": actualSize(nil)
            case "r": rotateRight(nil)
            case "R": rotateLeft(nil)
            case "f": window!.toggleFullScreen(nil)
            case "t": toggleStrip(nil)
            case "i": toggleDetails(nil)
            default: return false
            }
        }
        return true
    }

    // MARK: Toolbar

    private let items: [(id: String, label: String, symbol: String, action: Selector)] = [
        ("previous", "Previous", "chevron.left", #selector(previousItem(_:))),
        ("next", "Next", "chevron.right", #selector(nextItem(_:))),
        ("rotate", "Rotate", "rotate.right", #selector(rotateRight(_:))),
        ("trash", "Move to Trash", "trash", #selector(moveToTrash(_:))),
    ]

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.init("previous"), .init("next"), .flexibleSpace, .init("rotate"), .init("trash")]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(
        _ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier,
        willBeInsertedIntoToolbar flag: Bool
    ) -> NSToolbarItem? {
        guard let entry = items.first(where: { $0.id == id.rawValue }) else { return nil }
        let item = NSToolbarItem(itemIdentifier: id)
        item.label = entry.label
        item.toolTip = entry.label
        item.image = NSImage(systemSymbolName: entry.symbol, accessibilityDescription: entry.label)
        item.isBordered = true
        item.isNavigational = entry.id == "previous" || entry.id == "next"
        item.target = self
        item.action = entry.action
        return item
    }
}

/// Lays out the picture, the thumbnails below it and the details beside it,
/// and takes dropped files.
private final class ContentView: NSView {
    var fill: [NSView] = []
    var strip: NSView?
    var details: NSView?
    var onDrop: ((URL) -> Void)?

    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: 1100, height: 760))
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layout() {
        super.layout()
        var area = safeAreaRect
        if let strip, !strip.isHidden {
            strip.frame = NSRect(x: area.minX, y: area.minY, width: area.width, height: Strip.height)
            area.origin.y += Strip.height
            area.size.height -= Strip.height
        }
        if let details, !details.isHidden {
            details.frame = NSRect(
                x: area.maxX - DetailsView.width, y: area.minY, width: DetailsView.width,
                height: area.height)
            area.size.width -= DetailsView.width
        }
        fill.forEach { $0.frame = area }
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard let url = NSURL(from: sender.draggingPasteboard) as URL? else { return false }
        onDrop?(url)
        return true
    }
}
