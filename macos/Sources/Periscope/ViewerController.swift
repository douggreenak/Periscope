import AVKit
import AppKit
import CPeriscope
import UniformTypeIdentifiers

final class ViewerController: NSWindowController, NSToolbarDelegate, NSMenuItemValidation,
    NSToolbarItemValidation, NSWindowDelegate
{
    let loader: Loader
    let pictureView = PictureView()
    let strip: Strip
    let grid: Strip
    var zoom: Int?
    var sort = SortOrder(rawValue: UserDefaults.standard.integer(forKey: "sort")) ?? .name
    var descending = UserDefaults.standard.bool(forKey: "descending")
    /// The folder being shown, and the watch on it.
    var directory: URL?
    var watch: DispatchSourceFileSystemObject?
    var rescan: DispatchWorkItem?
    /// The watch on the file on screen, and its state when it was read.
    var fileWatch: DispatchSourceFileSystemObject?
    var shownStamp = ""
    var slideshow: Timer?
    var muted = false
    var repeats = false
    var endObserver: NSObjectProtocol?
    let details = DetailsView()
    let content = ContentView()
    lazy var exporter = Exporter(viewer: self, loader: loader)
    /// Which change of picture the full-quality version has arrived for.
    var sharp = 0
    /// Screen-sized pictures made ready for flipping.
    static let flipAhead = 24
    static let flipBehind = 4
    /// How long flipping must pause before full decodes and videos start.
    static let flipPause: TimeInterval = 0.15
    /// Which change of picture has reached the screen.
    var shown = 0
    /// The keypress being handled is a held key repeating.
    var repeating = false
    /// Waits for flipping to pause before the slower work.
    var settle: DispatchWorkItem?
    let playerView = AVPlayerView()
    let card = CardView()
    let spinner = NSProgressIndicator()
    /// How long a file may take before the window says it is busy.
    static let patience: TimeInterval = 0.4
    /// Set to stop making a copy of a video that can be played.
    var converting: Stop?
    var shortcuts: ShortcutsWindow?
    let textView = TextFileView()
    let tableView = TableFileView()
    /// The file whose source is asked for in place of its set-out form.
    private var source: URL?
    let pager = Pager()
    /// Names sound files, over the player's controls.
    let soundName = NSTextField(labelWithString: "")
    var places = Places()
    /// What was last looked for by name.
    var sought = ""
    /// The window stands in for Quick Look: Space and Esc close it.
    var peeking = false
    var onPeekEnd: (() -> Void)?
    /// Whether the app goes on without a window.
    var staysOpen: () -> Bool = { false }
    var mediaOnly = UserDefaults.standard.bool(forKey: "mediaOnly")
    /// The model or PDF on screen, and how it is being looked at.
    var scene: Scene?
    var page = 0
    var view = (yaw: Float(0.6), pitch: Float(0.5), zoom: Float(1))
    var drawing = false
    var redraw = false
    var files: [URL] = []
    var index = 0
    /// 1 after moving forwards, -1 after moving back.
    var direction = 1
    /// Bumped on every change of picture, so late results are dropped.
    var generation = 0
    var statusObservation: NSKeyValueObservation?
    let queue = DispatchQueue(label: "decode", qos: .userInitiated, attributes: .concurrent)

    init(loader: Loader) {
        self.loader = loader
        strip = Strip(loader: loader)
        grid = Strip(loader: loader, asGrid: true)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.collectionBehavior = .fullScreenPrimary
        window.acceptsMouseMovedEvents = true
        window.minSize = NSSize(width: 400, height: 300)
        window.isReleasedWhenClosed = false
        window.center()
        super.init(window: window)

        content.onDrop = { [weak self] in self?.open($0) }
        playerView.controlsStyle = .floating
        content.fill = [pictureView, playerView, textView, tableView, card, grid]
        content.strip = strip
        content.details = details
        for view in [pictureView, playerView, textView, tableView, card, grid, strip, details]
            as [NSView]
        {
            content.addSubview(view)
        }
        content.onMenu = { [weak self] in self?.contextMenu() }
        strip.onMenu = { [weak self] in self?.contextMenu() }
        grid.onMenu = { [weak self] in self?.contextMenu() }
        textView.onMenu = { [weak self] in self?.contextMenu() }
        strip.onFolderMenu = { [weak self] in self?.folderMenu() }
        grid.onFolderMenu = { [weak self] in self?.folderMenu() }
        content.exports = exporter.rows
        content.addSubview(exporter.rows)
        textView.isHidden = true
        tableView.isHidden = true
        tableView.cells.onMenu = { [weak self] in self?.contextMenu() }
        card.isHidden = true
        card.target = self
        spinner.style = .spinning
        spinner.isHidden = true
        spinner.translatesAutoresizingMaskIntoConstraints = false
        content.addSubview(spinner)
        pager.isHidden = true
        pager.back.target = self
        pager.back.action = #selector(previousPage(_:))
        pager.forward.target = self
        pager.forward.action = #selector(nextPage(_:))
        pager.translatesAutoresizingMaskIntoConstraints = false
        content.addSubview(pager)
        soundName.font = .boldSystemFont(ofSize: 18)
        soundName.textColor = .white
        soundName.translatesAutoresizingMaskIntoConstraints = false
        if let overlay = playerView.contentOverlayView {
            overlay.addSubview(soundName)
            NSLayoutConstraint.activate([
                soundName.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
                soundName.centerYAnchor.constraint(equalTo: overlay.centerYAnchor),
            ])
        }
        NSLayoutConstraint.activate([
            pager.centerXAnchor.constraint(equalTo: content.centerXAnchor),
            pager.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -104),
        ])
        UserDefaults.standard.register(defaults: ["thumbnails": true])
        strip.isHidden = !UserDefaults.standard.bool(forKey: "thumbnails")
        details.isHidden = !UserDefaults.standard.bool(forKey: "details")
        grid.isHidden = true
        grid.onChoose = { [weak self] in
            self?.leaveGrid($0)
            self?.enterFolder(nil)
        }
        pictureView.onZoom = { [weak self] in
            self?.zoom = $0
            self?.updateTitle()
        }
        strip.onChoose = { [weak self] in self?.go(to: $0) }
        NSLayoutConstraint.activate([
            spinner.centerXAnchor.constraint(equalTo: pictureView.centerXAnchor),
            spinner.centerYAnchor.constraint(equalTo: pictureView.centerYAnchor),
        ])
        window.contentView = content
        window.delegate = self

        let toolbar = NSToolbar(identifier: "viewer")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        shouldCascadeWindows = false
        lastFrame = UserDefaults.standard.string(forKey: "NSWindow Frame Viewer")
        windowFrameAutosaveName = "Viewer"
        showWelcome()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Where the window was last time, until it is back there.
    private var lastFrame: String?

    override func showWindow(_ sender: Any?) {
        super.showWindow(sender)
        // AppKit has the size right, but brings a window over from a second
        // display to the first.
        let numbers = (lastFrame ?? "").split(separator: " ").prefix(4).compactMap { Double($0) }
        lastFrame = nil
        guard numbers.count == 4, let size = window?.frame.size else { return }
        // What is saved may leave out the toolbar; the top edge is the same.
        let top = numbers[1] + numbers[3]
        let frame = NSRect(origin: NSPoint(x: numbers[0], y: top - size.height), size: size)
        if NSScreen.screens.contains(where: { $0.visibleFrame.contains(frame) }) {
            window?.setFrame(frame, display: true)
        }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        // An export carries on if the app does.
        staysOpen() || mayClose()
    }

    var onClose: (() -> Void)?

    func windowWillClose(_ notification: Notification) {
        rest()
        onClose?()
    }

    /// Gives back what the pictures took up, once the window has gone.
    func rest() {
        generation += 1
        settle?.cancel()
        stopSlideshow()
        stopVideo()
        closeScene()
        fileWatch?.cancel()
        fileWatch = nil
        watch?.cancel()
        watch = nil
        directory = nil
        files = []
        index = 0
        places = Places()
        window?.undoManager?.removeAllActions()
        setFiles()
        pictureView.show(nil)
        textView.show("")
        showWelcome()
        loader.rest()
    }

    /// Asks first if something is still being exported.
    func mayClose() -> Bool { (editor?.mayClose() ?? true) && exporter.mayClose() }

    func windowWillEnterFullScreen(_ notification: Notification) {
        content.fullScreen = true
        // Black surrounds pictures; text and the grid keep their own colours.
        pictureView.backgroundColor = .black
    }

    func windowWillExitFullScreen(_ notification: Notification) {
        content.fullScreen = false
        pictureView.backgroundColor = .windowBackgroundColor
    }

    func window(
        _ window: NSWindow,
        willUseFullScreenPresentationOptions proposed: NSApplication.PresentationOptions
    ) -> NSApplication.PresentationOptions {
        [.fullScreen, .autoHideMenuBar, .autoHideDock, .autoHideToolbar]
    }

    var current: URL? { files.indices.contains(index) ? files[index] : nil }
    private var canEdit = false
    private var editor: EditorSheet?

    func open(_ url: URL, remember: Bool = true) {
        stopSlideshow()
        let before = place
        guard let listing = openFolder(url, sort: sort, descending: descending, mediaOnly: mediaOnly)
        else {
            cannotOpen(url)
            return
        }
        files = listing.files
        index = listing.index
        var isDirectory: ObjCBool = false
        FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory)
        let folder = isDirectory.boolValue ? url : url.deletingLastPathComponent()
        if remember, let before, before.folder.standardizedFileURL != folder.standardizedFileURL {
            places.back.append(before)
            places.forward = []
        }
        follow(folder)
        setFiles()
        show()
        // A folder opens as a grid, a file as that picture.
        if isDirectory.boolValue && !files.isEmpty { enterGrid() }
    }

    private func cannotOpen(_ url: URL) {
        // Often macOS has not allowed it, which only a setting changes.
        let missing = access(url.path, F_OK) != 0 && errno == ENOENT
        let refused = access(url.path, R_OK) != 0 && errno == EPERM && !DiskAccess.granted
        let title = "Cannot Open “\(url.lastPathComponent)”"
        let why =
            missing
            ? "It is not there any more."
            : refused
                ? "macOS keeps it from Periscope. Full Disk Access, in Settings, allows it."
                : "It could not be read."
        guard current != nil, let window, window.attachedSheet == nil, !peeking else {
            let settings = ("Settings…", #selector(AppDelegate.showSettings(_:)))
            let other = ("Open Another…", #selector(openDocument(_:)))
            card.show(
                CardView.symbol("exclamationmark.triangle"), title, why,
                choices: refused ? [settings, other] : [other])
            showCard()
            return
        }
        // What is on screen stays there.
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = why
        alert.addButton(withTitle: "OK")
        if refused { alert.addButton(withTitle: "Settings…") }
        alert.beginSheetModal(for: window) {
            if $0 == .alertSecondButtonReturn {
                NSApp.sendAction(#selector(AppDelegate.showSettings(_:)), to: nil, from: nil)
            }
        }
    }

    func setFiles() {
        strip.setFiles(files)
        grid.setFiles(files)
    }

    /// Notices files added to and removed from the folder.
    func follow(_ folder: URL) {
        directory = folder
        watch?.cancel()
        watch = watcher(folder)
    }

    /// Calls for a new listing when `url` changes: a folder's entries, or a
    /// file's contents when it is overwritten in place.
    func watcher(_ url: URL) -> DispatchSourceFileSystemObject? {
        let descriptor = Darwin.open(url.path, O_EVTONLY)
        guard descriptor >= 0 else { return nil }
        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: descriptor, eventMask: [.write, .extend, .rename, .delete],
            queue: .main)
        source.setEventHandler { [weak self] in
            // Changes often come in bursts; wait for them to settle.
            self?.rescan?.cancel()
            let work = DispatchWorkItem { self?.refresh() }
            self?.rescan = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
        }
        source.setCancelHandler { Darwin.close(descriptor) }
        source.resume()
        return source
    }

    /// Lists the folder again, staying on `keep` or else the current file.
    func refresh(keep: URL? = nil) {
        guard let directory,
            let folder = openFolder(
                directory, sort: sort, descending: descending, mediaOnly: mediaOnly)
        else { return }
        let before = current
        let wanted = (keep ?? before)?.standardizedFileURL.path
        let found = folder.files.firstIndex { $0.standardizedFileURL.path == wanted }
        let changed = folder.files != files
        // Files come into an empty folder as they would show on opening it.
        let inGrid = !grid.isHidden || files.isEmpty
        // Reloading drops the highlight; put it back on what is still there.
        let kept = Set(keep == nil && inGrid && changed ? chosen : [])
        files = folder.files
        // If the current file has gone, stay at its place in the order.
        index = found ?? min(index, max(files.count - 1, 0))
        if changed { setFiles() }
        strip.revalidate()
        grid.revalidate()
        let rewritten = current.map { fileStamp($0) != shownStamp } ?? false
        if current != before || (rewritten && !inGrid) {
            show()
            if inGrid { enterGrid() }
        } else {
            strip.select(index)
            // A listing that is the same must not undo a longer highlight.
            if changed || keep != nil { grid.select(index) }
            updateTitle()
        }
        if kept.count > 1 {
            grid.highlight(files.indices.filter { kept.contains(files[$0]) })
        }
    }

    func updateTitle() {
        guard let url = current else { return }
        window?.title = url.lastPathComponent
        var subtitle = "\(index + 1) of \(files.count)"
        if let zoom, !pictureView.isHidden, Kind.of(url) == .image { subtitle += " · \(zoom)%" }
        window?.subtitle = subtitle
    }

    func enterGrid() {
        guard !files.isEmpty else { return }
        stopSlideshow()
        stopVideo()
        closeScene()
        loader.readAhead([])
        showOnly(grid)
        content.needsLayout = true
        content.layoutSubtreeIfNeeded()
        grid.select(index)
        grid.takeFocus()
        updateTitle()
    }

    func leaveGrid(_ chosen: Int) {
        guard files.indices.contains(chosen) else { return }
        index = chosen
        // The last picture viewed must not flash up while this one loads.
        pictureView.show(nil)
        showOnly(pictureView)
        window?.makeFirstResponder(nil)
        show()
    }

    func stopVideo() {
        converting?.stop()
        converting = nil
        statusObservation = nil
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        endObserver = nil
        playerView.player?.pause()
        playerView.player = nil
        soundName.stringValue = ""
    }

    func showOnly(_ view: NSView) {
        for candidate in [pictureView, playerView, textView, tableView, card, grid] as [NSView] {
            candidate.isHidden = candidate !== view
        }
        // Only the sheet on screen is held on to.
        if view !== tableView { tableView.show(nil) }
        spinner.isHidden = true
        spinner.stopAnimation(nil)
        content.nothing = current == nil
        // The row would only repeat the grid.
        strip.isHidden =
            view === grid || slideshow != nil || !UserDefaults.standard.bool(forKey: "thumbnails")
        content.needsLayout = true
    }

    /// Shows the card, which has been filled in.
    func showCard() {
        showOnly(card)
        if current == nil {
            window?.title = directory?.lastPathComponent ?? "Periscope"
            window?.subtitle = ""
        }
    }

    func showWelcome() {
        card.show(
            NSApp.applicationIconImage, "Open Anything",
            "Photos, videos, documents, 3D models and almost any other file. "
                + "Choose one, or drop it here.\n"
                + "The arrow keys then go through everything in its folder.",
            choices: [("Open…", #selector(openDocument(_:)))])
        showCard()
    }

    func showEmpty() {
        let above = ("Enclosing Folder", #selector(goUp(_:)))
        if mediaOnly {
            card.show(
                CardView.symbol("photo.on.rectangle"), "No Photos or Videos Here",
                "Other files in this folder are not listed.",
                choices: [("Show All Files", #selector(toggleMediaOnly(_:))), above])
        } else {
            card.show(
                CardView.symbol("folder"), "Empty Folder",
                choices: [above, ("Open…", #selector(openDocument(_:)))])
        }
        showCard()
    }

    func showTrouble(_ why: String) {
        card.show(
            CardView.symbol("exclamationmark.triangle"), "Cannot Show This File", why,
            choices: [("Open in Default App", #selector(openInDefault(_:)))])
        showCard()
    }

    /// Says that the window is busy, if this file is still not shown in a while.
    func wait(for generation: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.patience) { [weak self] in
            guard let self, self.generation == generation, self.shown != generation,
                self.grid.isHidden
            else { return }
            // Not the picture before, which may look like this one.
            self.pictureView.show(nil)
            self.showOnly(self.pictureView)
            self.spinner.isHidden = false
            self.spinner.startAnimation(nil)
        }
    }

    /// Puts the current file on screen: at once with whatever is ready, and in
    /// full once no other change follows.
    func show() {
        generation += 1
        let generation = generation
        settle?.cancel()
        stopVideo()
        closeScene()
        if !grid.isHidden { showOnly(pictureView) }
        fileWatch?.cancel()
        fileWatch = current.flatMap { watcher($0) }
        canEdit = current.map { ps_editable($0.path) } ?? false
        shownStamp = current.map(fileStamp) ?? ""
        // Nothing but the pictures coming up should compete with this one.
        loader.prefetch([])

        guard let url = current else {
            details.show([])
            pictureView.show(nil)
            showEmpty()
            return
        }
        updateTitle()
        readAhead()
        strip.select(index)

        let kind = Kind.of(url)
        if kind == .video {
            pictureView.show(nil)
            showOnly(pictureView)
            shown = generation
        } else if kind != .image {
            pictureView.show(nil)
            card.show(
                fileIcon(url), url.lastPathComponent,
                choices: kind == .folder ? [("Open Folder", #selector(enterFolder(_:)))] : [])
            showOnly(card)
            window?.makeFirstResponder(nil)
            shown = generation
        } else if let ready = loader.quickReady(url) {
            showQuick(ready.picture, ready.complete, generation)
        } else {
            wait(for: generation)
            queue.async { [loader] in
                let made = loader.quick(url)
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.generation == generation else { return }
                    if let made {
                        self.showQuick(made.picture, made.complete, generation)
                    } else {
                        // The full load says what is wrong.
                        self.loadFull(generation)
                    }
                }
            }
        }

        // Starting videos and full decodes would only be thrown away while the
        // key is still down.
        let work = DispatchWorkItem { [weak self] in self?.settled(generation) }
        settle = work
        DispatchQueue.main.asyncAfter(
            deadline: .now() + (repeating ? Self.flipPause : 0), execute: work)
    }

    func showQuick(_ picture: Picture, _ complete: Bool, _ generation: Int) {
        if sharp == generation { return }
        if complete {
            present(picture, generation)
            return
        }
        shown = generation
        if !grid.isHidden { return }
        showOnly(pictureView)
        // The first frame of an animation is at its real size already.
        pictureView.show(picture.frames[0].image, preview: picture.frames[0].delay == 0)
        noteTiming("preview")
    }

    func noteTiming(_ what: String) {
        if ProcessInfo.processInfo.environment["PERISCOPE_TIMING"] != nil {
            let ms = -launched.timeIntervalSinceNow * 1000
            FileHandle.standardError.write(Data("\(what) ready \(Int(ms)) ms after start\n".utf8))
        }
    }

    func settled(_ generation: Int) {
        guard self.generation == generation, grid.isHidden, let url = current else { return }
        showDetails()
        switch Kind.of(url) {
        case .video, .audio:
            play(url, generation)
        case .text, .other:
            showText(url, generation)
        case .folder:
            break
        case .image:
            if Scene.isFor(url) {
                openScene(url, generation)
            } else if loader.quickReady(url)?.complete != true {
                loadFull(generation)
            }
            prefetch()
        }
    }

    func showText(_ url: URL, _ generation: Int) {
        let source = self.source == url
        queue.async {
            let table = source ? nil : TableFile(url)
            let document = source || table != nil ? nil : documentText(url)
            let text = table == nil && document == nil ? fileText(url) : ""
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation, self.grid.isHidden else { return }
                if let table {
                    self.tableView.show(table)
                    self.showOnly(self.tableView)
                    self.window?.makeFirstResponder(self.tableView.cells)
                    return
                }
                if let document {
                    self.textView.show(document)
                } else {
                    self.textView.show(text)
                }
                self.showOnly(self.textView)
                self.window?.makeFirstResponder(self.textView.text)
            }
        }
    }

    /// Opens the editor over the window. A clear step of its own, so that no
    /// stray key can change a file.
    @objc func editFile(_ sender: Any?) {
        guard let url = current, grid.isHidden, canEdit, let window,
            window.attachedSheet == nil
        else { return }
        slideshow?.invalidate()
        slideshow = nil
        var why: UnsafeMutablePointer<CChar>?
        guard let handle = ps_edit_open(url.path, &why) else {
            let alert = NSAlert()
            alert.messageText = "Cannot Edit This File"
            alert.informativeText = taken(why)
            alert.beginSheetModal(for: window)
            return
        }
        let editor = EditorSheet(
            handle, url: url, over: window,
            saved: { [weak self] in self?.show() },
            closed: { [weak self] in self?.editor = nil })
        self.editor = editor
        editor.begin()
    }

    /// Turns between a document set out and what is written in its file.
    @objc func toggleSource(_ sender: Any?) {
        guard let url = current, grid.isHidden else { return }
        switch Kind.of(url) {
        case .text, .other: break
        default: return
        }
        source = source == url ? nil : url
        showText(url, generation)
    }

    /// Keys that move about a sheet. Left and right still turn to other files,
    /// until a cell is picked.
    private func sheetKey(_ event: NSEvent) -> Bool {
        let cells = tableView.cells
        let shift = event.modifierFlags.contains(.shift)
        let held = cells.hasPicked
        switch event.keyCode {
        case 53 where held: cells.unpick()  // escape
        case 126 where held || shift: cells.move(rows: -1, columns: 0, stretch: shift)
        case 125 where held || shift: cells.move(rows: 1, columns: 0, stretch: shift)
        case 123 where held: cells.move(rows: 0, columns: -1, stretch: shift)
        case 124 where held: cells.move(rows: 0, columns: 1, stretch: shift)
        case 126: cells.scroll(rows: -3)
        case 125: cells.scroll(rows: 3)
        case 116: cells.scrollPage(-1)
        case 121: cells.scrollPage(1)
        case 115: cells.scrollToEnd(false)
        case 119: cells.scrollToEnd(true)
        default: return false
        }
        return true
    }

    func closeScene() {
        scene = nil
        pager.isHidden = true
        pictureView.onTurn = nil
        redraw = false
    }

    /// Opens a model or PDF, so that it can be turned or paged through.
    func openScene(_ url: URL, _ generation: Int) {
        queue.async {
            // The picture of it says what is wrong, if anything.
            guard let opened = Scene(url) else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation, self.grid.isHidden else { return }
                self.scene = opened
                self.page = 0
                self.view = (0.6, 0.5, 1)
                if opened.pages > 1 {
                    self.pager.show(page: 0, of: opened.pages)
                    self.pager.isHidden = false
                }
                if opened.pages == 0 {
                    self.pictureView.onTurn = { [weak self] in self?.turn($0) }
                    // A picture still on its way would undo the turning.
                    self.sharp = generation
                    self.drawModel()
                }
            }
        }
    }

    func turn(_ by: Turn) {
        switch by {
        case .drag(let x, let y):
            view.yaw += Float(x) * 0.01
            view.pitch = min(max(view.pitch + Float(y) * 0.01, -1.57), 1.57)
        case .zoom(let factor):
            view.zoom = min(max(view.zoom * Float(factor), 0.05), 50)
        }
        drawModel()
    }

    /// Draws the model as now viewed; changes made meanwhile are drawn next.
    func drawModel() {
        guard let scene, scene.pages == 0 else { return }
        if drawing {
            redraw = true
            return
        }
        drawing = true
        let scale = window?.backingScaleFactor ?? 1
        let width = Int(max(pictureView.bounds.width * scale, 640))
        let height = Int(max(pictureView.bounds.height * scale, 480))
        let (yaw, pitch, zoom) = view
        let generation = generation
        scene.queue.async {
            let image = scene.view(
                yaw: yaw, pitch: pitch, zoom: zoom, width: width, height: height)
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.drawing = false
                if self.generation == generation, self.grid.isHidden, let image {
                    self.showOnly(self.pictureView)
                    self.pictureView.show(image, preview: true)
                }
                if self.redraw {
                    self.redraw = false
                    self.drawModel()
                }
            }
        }
    }

    func turnPage(_ by: Int) {
        guard let scene, scene.pages > 1 else { return }
        let target = min(max(page + by, 0), scene.pages - 1)
        if target == page { return }
        page = target
        pager.show(page: target, of: scene.pages)
        let generation = generation
        scene.queue.async {
            let image = scene.page(target)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation, self.page == target else { return }
                if let image { self.pictureView.show(image, preview: true) }
            }
        }
    }

    @objc func previousPage(_ sender: Any?) { turnPage(-1) }
    @objc func nextPage(_ sender: Any?) { turnPage(1) }

    func loadFull(_ generation: Int) {
        guard let url = current else { return }
        queue.async { [loader] in
            let result = loader.load(url)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation, self.sharp != generation else {
                    return
                }
                switch result {
                case .success(let picture):
                    self.present(picture, generation)
                case .failure(let error):
                    self.shown = generation
                    self.pictureView.show(nil)
                    self.showTrouble(error.message)
                }
            }
        }
    }

    func present(_ picture: Picture, _ generation: Int) {
        sharp = generation
        shown = generation
        if !grid.isHidden { return }
        showOnly(pictureView)
        pictureView.show(picture.frames[0].image)
        updateTitle()
        noteTiming("picture")
        if picture.frames.count > 1 { animate(picture, 0, generation) }
    }

    /// Offers to convert what macOS cannot play, or does it if it can be done now.
    func showUnplayable(_ generation: Int) {
        guard self.generation == generation, grid.isHidden else { return }
        stopVideo()
        guard let download = playableDownload() else {
            return showTrouble("macOS cannot play this format.")
        }
        if download == 0 { return convertToPlay(nil) }
        card.show(
            current.map(fileIcon), "macOS Cannot Play This by Itself",
            "Periscope can, with a converter that it downloads once "
                + "(\((download + 999_999) / 1_000_000) MB).",
            choices: [
                ("Download and Play", #selector(convertToPlay(_:))),
                ("Open in Default App", #selector(openInDefault(_:))),
            ])
        showCard()
    }

    /// Makes a copy of the video or sound that macOS can play, then plays it.
    @objc func convertToPlay(_ sender: Any?) {
        guard let url = current else { return }
        let generation = generation
        card.show(
            fileIcon(url), "Getting This Ready to Play",
            "macOS cannot play it as it is, so Periscope is making a copy that it can. "
                + "The file itself stays as it was.",
            choices: [("Open in Default App", #selector(openInDefault(_:)))])
        card.part = 0
        showCard()
        let stop = Stop()
        converting = stop
        queue.async { [loader] in
            var told = -1
            let made = loader.playable(url) { part in
                let now = Int(part * 200)
                if now != told {
                    told = now
                    DispatchQueue.main.async { [weak self] in
                        if self?.converting === stop { self?.card.part = part }
                    }
                }
                return !stop.asked
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.converting === stop, self.generation == generation else {
                    return
                }
                self.converting = nil
                switch made {
                case .success(let copy): self.play(copy, generation, converted: true)
                case .failure(let error): self.showTrouble(error.message)
                }
            }
        }
    }

    /// Plays `file`: the current one, or a copy of it that macOS can play.
    func play(_ file: URL, _ generation: Int, converted: Bool = false) {
        guard let url = current else { return }
        let item = AVPlayerItem(url: file)
        let failed = { [weak self] in
            guard let self, self.generation == generation else { return }
            if converted {
                self.stopVideo()
                self.showTrouble("macOS cannot play this format.")
            } else {
                self.showUnplayable(generation)
            }
        }
        statusObservation = item.observe(\.status) { item, _ in
            if item.status == .failed { DispatchQueue.main.async(execute: failed) }
        }
        playerView.player = AVPlayer(playerItem: item)
        playerView.player?.isMuted = muted
        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main
        ) { [weak self] _ in
            guard let self, self.repeats else { return }
            self.playerView.player?.seek(to: .zero)
            self.playerView.player?.play()
        }
        soundName.stringValue = Kind.of(url) == .audio ? url.lastPathComponent : ""
        if Kind.of(url) == .video {
            // Without this the window would only stay black.
            Task { @MainActor in
                guard let tracks = try? await item.asset.loadTracks(withMediaType: .video) else {
                    return
                }
                var drawable = tracks.isEmpty
                for track in tracks where !drawable {
                    drawable = (try? await track.load(.isDecodable)) ?? true
                }
                if !drawable { failed() }
            }
        }
        showOnly(playerView)
        playerView.player?.play()
    }

    /// Has the pictures coming up made ready, mostly in the direction of travel.
    func readAhead() {
        let count = files.count
        if count == 0 { return }
        var seen = Set<Int>()
        let order = Array(0...Self.flipAhead) + (1...Self.flipBehind).map { -$0 }
        let wanted = order.compactMap { distance -> URL? in
            let i = ((index + distance * direction) % count + count) % count
            return seen.insert(i).inserted && Kind.of(files[i]) == .image ? files[i] : nil
        }
        loader.readAhead(wanted)
    }

    func animate(_ picture: Picture, _ frame: Int, _ generation: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + picture.frames[frame].delay) {
            [weak self] in
            guard let self, self.generation == generation else { return }
            let next = (frame + 1) % picture.frames.count
            self.pictureView.setFrame(picture.frames[next].image)
            self.animate(picture, next, generation)
        }
    }

    func prefetch() {
        var wanted: [URL] = []
        let count = files.count
        // Nearest first: the next one, the one just left, then further ahead.
        for distance in [1, -1, 2, 3] where count > 1 {
            let i = ((index + distance * direction) % count + count) % count
            if i != index && Kind.of(files[i]) == .image && !wanted.contains(files[i]) {
                wanted.append(files[i])
            }
        }
        loader.prefetch(wanted)
    }

    func go(to target: Int) {
        guard !files.isEmpty else { return }
        let wrapped = (target % files.count + files.count) % files.count
        if wrapped != index || !grid.isHidden {
            index = wrapped
            show()
        }
    }

    // MARK: Actions, shared by the menu, toolbar and keyboard.

    @objc func fullScreenButton(_ sender: Any?) { window?.toggleFullScreen(nil) }

    @objc func toggleGrid(_ sender: Any?) {
        if grid.isHidden {
            enterGrid()
        } else {
            leaveGrid(grid.selected ?? index)
        }
    }

    @objc func toggleSlideshow(_ sender: Any?) {
        if slideshow != nil {
            stopSlideshow()
            return
        }
        guard files.count > 1 else { return }
        if !grid.isHidden { leaveGrid(grid.selected ?? index) }
        if !window!.styleMask.contains(.fullScreen) { window!.toggleFullScreen(nil) }
        slideshow = Timer.scheduledTimer(withTimeInterval: 4, repeats: true) { [weak self] _ in
            // A video plays to its end before the show moves on.
            if let self, self.converting == nil, (self.playerView.player?.rate ?? 0) == 0 {
                self.nextItem(nil)
            }
        }
        // Nothing but the pictures.
        strip.isHidden = true
        details.isHidden = true
        content.needsLayout = true
    }

    func stopSlideshow() {
        guard slideshow != nil else { return }
        slideshow?.invalidate()
        slideshow = nil
        strip.isHidden = !grid.isHidden || !UserDefaults.standard.bool(forKey: "thumbnails")
        details.isHidden = !UserDefaults.standard.bool(forKey: "details")
        content.needsLayout = true
        if window?.styleMask.contains(.fullScreen) == true { window?.toggleFullScreen(nil) }
    }

    @objc func sortBy(_ sender: NSMenuItem) {
        sort = SortOrder(rawValue: sender.tag) ?? .name
        UserDefaults.standard.set(sort.rawValue, forKey: "sort")
        refresh()
    }

    @objc func reverseOrder(_ sender: Any?) {
        descending.toggle()
        UserDefaults.standard.set(descending, forKey: "descending")
        refresh()
    }

    /// Goes into the current file, if it is a folder.
    @objc func enterFolder(_ sender: Any?) {
        guard let url = current, Kind.of(url) == .folder else { return }
        open(url)
    }

    /// Opens the folder above, on the one just left.
    @objc func goUp(_ sender: Any?) {
        guard let here = directory?.standardizedFileURL, here.path != "/" else { return }
        open(here.deletingLastPathComponent())
        if let at = files.firstIndex(where: { $0.standardizedFileURL.path == here.path }) {
            index = at
            strip.select(at)
            grid.select(at)
            updateTitle()
        }
    }

    @objc func toggleMediaOnly(_ sender: Any?) {
        mediaOnly.toggle()
        UserDefaults.standard.set(mediaOnly, forKey: "mediaOnly")
        refresh()
    }

    @objc func showShortcuts(_ sender: Any?) {
        if shortcuts == nil { shortcuts = ShortcutsWindow() }
        shortcuts?.present(over: window)
    }

    func seek(_ seconds: Double) {
        guard let player = playerView.player else { return }
        let time = player.currentTime() + CMTime(seconds: seconds, preferredTimescale: 600)
        player.seek(to: max(time, .zero), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    /// In the grid, file commands act on the highlighted file.
    func selectFromGrid() {
        if !grid.isHidden, let chosen = grid.selected { index = chosen }
    }

    @objc func openDocument(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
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
    @objc func fitToWindow(_ sender: Any?) {
        if pictureView.onTurn != nil {
            view = (0.6, 0.5, 1)
            drawModel()
        } else {
            pictureView.fit()
        }
    }
    @objc func actualSize(_ sender: Any?) { pictureView.actualSize() }
    @objc func zoomIn(_ sender: Any?) {
        if pictureView.onTurn != nil { turn(.zoom(1.25)) } else { pictureView.zoom(by: 1.25) }
    }
    @objc func zoomOut(_ sender: Any?) {
        if pictureView.onTurn != nil { turn(.zoom(0.8)) } else { pictureView.zoom(by: 0.8) }
    }
    @objc func rotateRight(_ sender: Any?) { pictureView.rotate(clockwise: true) }
    @objc func rotateLeft(_ sender: Any?) { pictureView.rotate(clockwise: false) }

    @objc func toggleStrip(_ sender: Any?) {
        let shown = !UserDefaults.standard.bool(forKey: "thumbnails")
        UserDefaults.standard.set(shown, forKey: "thumbnails")
        strip.isHidden = !shown || !grid.isHidden
        content.needsLayout = true
    }

    @objc func toggleDetails(_ sender: Any?) {
        details.isHidden.toggle()
        UserDefaults.standard.set(!details.isHidden, forKey: "details")
        content.needsLayout = true
        showDetails()
    }

    func showDetails() {
        guard !details.isHidden, let url = current else { return }
        let generation = generation
        queue.async {
            var rows = fileInfo(url)
            rows.insert(contentsOf: systemInfo(url), at: min(1, rows.count))
            DispatchQueue.main.async { [weak self] in
                if self?.generation == generation { self?.details.show(rows) }
            }
        }
    }

    @objc func exportItem(_ sender: Any?) {
        selectFromGrid()
        if let url = current { exporter.ask(url) }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        // Nothing behind the editor's sheet may be moved, renamed or binned.
        if window?.attachedSheet != nil { return false }
        if item.action == #selector(editFile(_:)) { return canEdit }
        if item.action == #selector(sortBy(_:)) {
            item.state = item.tag == sort.rawValue ? .on : .off
            return true
        }
        if item.action == #selector(reverseOrder(_:)) {
            item.state = descending ? .on : .off
            return true
        }
        if item.action == #selector(toggleMediaOnly(_:)) {
            item.state = mediaOnly ? .on : .off
            return true
        }
        if let allowed = allows(item) { return allowed }
        let always: [Selector] = [
            #selector(openDocument(_:)), #selector(showShortcuts(_:)),
            #selector(fullScreenButton(_:)),
        ]
        return current != nil || always.contains { $0 == item.action }
    }

    /// Keys without Command; those with it belong to the menu.
    func handleKey(_ event: NSEvent) -> Bool {
        if !event.modifierFlags.intersection([.command, .control, .option]).isEmpty { return false }
        // A sheet has its own keys.
        if window?.attachedSheet != nil { return false }
        if peeking && (event.keyCode == 49 || event.keyCode == 53) {
            // Held down, Space would close it as soon as it opened.
            if !event.isARepeat { onPeekEnd?() }
            return true
        }
        if !grid.isHidden {
            // Arrows belong to the grid.
            switch event.charactersIgnoringModifiers {
            case "g": toggleGrid(nil)
            case "f": window!.toggleFullScreen(nil)
            case "?": showShortcuts(nil)
            default:
                if event.keyCode == 53 {
                    toggleGrid(nil)
                } else if event.keyCode == 49, let at = grid.selected {
                    // As Space does in Finder.
                    leaveGrid(at)
                } else if event.keyCode == 36 || event.keyCode == 76 {
                    if !event.isARepeat { renameItem(nil) }
                } else if event.keyCode == 117 {
                    moveToTrash(nil)
                } else {
                    return false
                }
            }
            return true
        }
        if !tableView.isHidden && sheetKey(event) { return true }
        // Text scrolls for itself: up, down, the page keys, Home and End.
        if !textView.isHidden && [126, 125, 116, 121, 115, 119].contains(event.keyCode) {
            return false
        }
        if let scene, scene.pages > 1 {
            switch event.keyCode {
            case 126, 116:
                previousPage(nil)
                return true
            case 125, 121:
                nextPage(nil)
                return true
            default: break
            }
        }
        if event.keyCode == 36 || event.keyCode == 76 {
            // Renames, as in Finder; ⌘↓ opens.
            if !event.isARepeat && !peeking { renameItem(nil) }
            return true
        }
        let shift = event.modifierFlags.contains(.shift)
        // Every picture passed gets seen: a held key waits for the screen.
        let flips = [123, 116, 51, 124, 121, 49].contains(event.keyCode) && !shift
        if flips && event.isARepeat && shown != generation && playerView.player == nil {
            return true
        }
        repeating = flips && event.isARepeat
        defer { repeating = false }
        switch event.keyCode {
        case 123 where shift && playerView.player != nil: seek(-5)
        case 124 where shift && playerView.player != nil: seek(5)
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
        case 53 where slideshow != nil: stopSlideshow()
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
            case "g": toggleGrid(nil)
            case "s": toggleSlideshow(nil)
            case "?": showShortcuts(nil)
            case "/" where shift: showShortcuts(nil)
            case "m":
                muted.toggle()
                playerView.player?.isMuted = muted
            case "l": repeats.toggle()
            default: return false
            }
        }
        return true
    }

    // MARK: Toolbar

    let items: [(id: String, label: String, symbol: String, action: Selector)] = [
        ("open", "Open (⌘O)", "folder", #selector(openDocument(_:))),
        ("previous", "Previous (←)", "chevron.left", #selector(previousItem(_:))),
        ("next", "Next (→)", "chevron.right", #selector(nextItem(_:))),
        ("grid", "Grid (G)", "square.grid.2x2", #selector(toggleGrid(_:))),
        ("up", "Enclosing Folder (⌘↑)", "arrow.up", #selector(goUp(_:))),
        ("rotate", "Rotate (R)", "rotate.right", #selector(rotateRight(_:))),
        (
            "default", "Open in Default App (⌥⌘O)", "arrow.up.forward.app",
            #selector(openInDefault(_:))
        ),
        ("edit", "Edit (⇧⌘E)", "pencil", #selector(editFile(_:))),
        ("export", "Export (⌘E)", "square.and.arrow.up", #selector(exportItem(_:))),
        ("trash", "Move to Trash (⌘⌫)", "trash", #selector(moveToTrash(_:))),
        (
            "fullscreen", "Full Screen (F)", "arrow.up.left.and.arrow.down.right",
            #selector(fullScreenButton(_:))
        ),
    ]

    /// Buttons that would do nothing are greyed.
    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        if window?.attachedSheet != nil { return false }
        switch item.itemIdentifier.rawValue {
        case "edit": return canEdit
        case "open", "fullscreen": return true
        case "up": return directory != nil
        case "rotate": return current != nil && !pictureView.isHidden && pictureView.onTurn == nil
        default: return current != nil
        }
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [
            .init("open"), .init("previous"), .init("next"), .init("up"), .flexibleSpace, .init("grid"), .init("rotate"),
            .init("edit"), .init("default"), .init("export"), .init("trash"), .init("fullscreen"),
        ]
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
        item.label = entry.label.components(separatedBy: " (")[0]
        item.toolTip = entry.label
        item.image = NSImage(systemSymbolName: entry.symbol, accessibilityDescription: entry.label)
        item.isBordered = true
        item.isNavigational = ["open", "previous", "next"].contains(entry.id)
        item.target = self
        item.action = entry.action
        return item
    }
}

/// Asks work on another thread to stop.
final class Stop: @unchecked Sendable {
    private let lock = NSLock()
    private var set = false
    var asked: Bool { lock.withLock { set } }
    func stop() { lock.withLock { set = true } }
}

/// Lays out the picture, the thumbnails below it and the details beside it,
/// and takes dropped files.
final class ContentView: NSView {
    var fill: [NSView] = []
    var strip: NSView?
    /// Exports under way, just above the thumbnails.
    var exports: NSStackView?
    var details: NSView?
    /// No file is open, so there are no details either.
    var nothing = false
    var onDrop: ((URL) -> Void)?
    var onMenu: (() -> NSMenu?)?

    /// Right clicks on the picture and whatever else has no menu of its own.
    override func menu(for event: NSEvent) -> NSMenu? { onMenu?() }

    /// In full screen the row lies over the picture, out of sight until the
    /// pointer comes near the bottom.
    var fullScreen = false {
        didSet {
            revealed = false
            (strip as? NSScrollView)?.drawsBackground = fullScreen
            needsLayout = true
        }
    }
    private var revealed = false

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach { removeTrackingArea($0) }
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        guard fullScreen, let strip else { return }
        let near = convert(event.locationInWindow, from: nil).y < Strip.height + 24
        if near == revealed { return }
        revealed = near
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.2
            strip.animator().setFrameOrigin(
                NSPoint(x: 0, y: near ? 0 : -Strip.height))
        }
    }

    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: 1100, height: 760))
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layout() {
        super.layout()
        var area = safeAreaRect
        if fullScreen {
            strip?.frame = NSRect(
                x: 0, y: revealed ? 0 : -Strip.height, width: bounds.width, height: Strip.height)
            area = bounds
        } else if let strip, !strip.isHidden {
            strip.frame = NSRect(x: area.minX, y: area.minY, width: area.width, height: Strip.height)
            area.origin.y += Strip.height
            area.size.height -= Strip.height
        }
        if let exports, !exports.isHidden {
            // Full screen is for the picture alone.
            let height = CGFloat(exports.arrangedSubviews.count) * Exporter.rowHeight
            exports.frame = NSRect(
                x: area.minX, y: fullScreen ? -height : area.minY, width: area.width,
                height: height)
            if !fullScreen {
                area.origin.y += height
                area.size.height -= height
            }
        }
        if let details, !details.isHidden, nothing {
            details.frame = .zero
        } else if let details, !details.isHidden {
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
