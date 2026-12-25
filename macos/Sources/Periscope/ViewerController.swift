import AVKit
import AppKit
import UniformTypeIdentifiers

final class ViewerController: NSWindowController, NSToolbarDelegate, NSMenuItemValidation,
    NSWindowDelegate
{
    private let loader: Loader
    private let pictureView = PictureView()
    private let strip: Strip
    private let grid: Strip
    private var zoom: Int?
    private var sort = SortOrder(rawValue: UserDefaults.standard.integer(forKey: "sort")) ?? .name
    private var descending = UserDefaults.standard.bool(forKey: "descending")
    /// The folder being shown, and the watch on it.
    private var directory: URL?
    private var watch: DispatchSourceFileSystemObject?
    private var rescan: DispatchWorkItem?
    /// The watch on the file on screen, and its state when it was read.
    private var fileWatch: DispatchSourceFileSystemObject?
    private var shownStamp = ""
    private var slideshow: Timer?
    private var muted = false
    private var repeats = false
    private var endObserver: NSObjectProtocol?
    private let details = DetailsView()
    private let content = ContentView()
    private lazy var exporter = Exporter(viewer: self, loader: loader)
    /// Which change of picture the full-quality version has arrived for.
    private var sharp = 0
    /// Screen-sized pictures made ready for flipping.
    private static let flipAhead = 24
    private static let flipBehind = 4
    /// How long flipping must pause before full decodes and videos start.
    private static let flipPause: TimeInterval = 0.15
    /// Which change of picture has reached the screen.
    private var shown = 0
    /// The keypress being handled is a held key repeating.
    private var repeating = false
    /// Waits for flipping to pause before the slower work.
    private var settle: DispatchWorkItem?
    private let playerView = AVPlayerView()
    private let message = NSTextField(wrappingLabelWithString: "")
    private let card = CardView()
    private let textView = TextFileView()
    private let pager = Pager()
    /// Names sound files, over the player's controls.
    private let soundName = NSTextField(labelWithString: "")
    private var mediaOnly = UserDefaults.standard.bool(forKey: "mediaOnly")
    /// The model or PDF on screen, and how it is being looked at.
    private var scene: Scene?
    private var page = 0
    private var view = (yaw: Float(0.6), pitch: Float(0.5), zoom: Float(1))
    private var drawing = false
    private var redraw = false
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
        grid = Strip(loader: loader, asGrid: true)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.collectionBehavior = .fullScreenPrimary
        window.acceptsMouseMovedEvents = true
        window.minSize = NSSize(width: 400, height: 300)
        window.center()
        window.setFrameAutosaveName("Viewer")
        super.init(window: window)

        content.onDrop = { [weak self] in self?.open($0) }
        message.alignment = .center
        message.textColor = .secondaryLabelColor
        message.font = .systemFont(ofSize: 15)
        playerView.controlsStyle = .floating
        content.fill = [pictureView, playerView, textView, card, grid]
        content.strip = strip
        content.details = details
        for view in [pictureView, playerView, textView, card, grid, strip, details] as [NSView] {
            content.addSubview(view)
        }
        content.exports = exporter.rows
        content.addSubview(exporter.rows)
        textView.isHidden = true
        card.isHidden = true
        card.enter.target = self
        card.enter.action = #selector(enterFolder(_:))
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
        message.translatesAutoresizingMaskIntoConstraints = false
        content.addSubview(message)
        NSLayoutConstraint.activate([
            message.centerXAnchor.constraint(equalTo: content.centerXAnchor),
            message.centerYAnchor.constraint(equalTo: content.centerYAnchor),
            message.widthAnchor.constraint(lessThanOrEqualTo: content.widthAnchor, constant: -40),
        ])
        window.contentView = content
        window.delegate = self

        let toolbar = NSToolbar(identifier: "viewer")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        showMessage("Press ⌘O, or drop a file or folder here.")
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func windowShouldClose(_ sender: NSWindow) -> Bool { mayClose() }

    /// Asks first if something is still being exported.
    func mayClose() -> Bool { exporter.mayClose() }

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

    func open(_ url: URL) {
        stopSlideshow()
        guard let folder = openFolder(url, sort: sort, descending: descending, mediaOnly: mediaOnly)
        else {
            showMessage("Cannot open \(url.lastPathComponent).")
            return
        }
        files = folder.files
        index = folder.index
        var isDirectory: ObjCBool = false
        FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory)
        follow(isDirectory.boolValue ? url : url.deletingLastPathComponent())
        setFiles()
        show()
        // A folder opens as a grid, a file as that picture.
        if isDirectory.boolValue && !files.isEmpty { enterGrid() }
    }

    private func setFiles() {
        strip.setFiles(files)
        grid.setFiles(files)
    }

    /// Notices files added to and removed from the folder.
    private func follow(_ folder: URL) {
        directory = folder
        watch?.cancel()
        watch = watcher(folder)
    }

    /// Calls for a new listing when `url` changes: a folder's entries, or a
    /// file's contents when it is overwritten in place.
    private func watcher(_ url: URL) -> DispatchSourceFileSystemObject? {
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
    private func refresh(keep: URL? = nil) {
        guard let directory,
            let folder = openFolder(
                directory, sort: sort, descending: descending, mediaOnly: mediaOnly)
        else { return }
        let before = current
        let wanted = (keep ?? before)?.standardizedFileURL.path
        let found = folder.files.firstIndex { $0.standardizedFileURL.path == wanted }
        let changed = folder.files != files
        files = folder.files
        // If the current file has gone, stay at its place in the order.
        index = found ?? min(index, max(files.count - 1, 0))
        if changed { setFiles() }
        let inGrid = !grid.isHidden
        strip.revalidate()
        grid.revalidate()
        let rewritten = current.map { fileStamp($0) != shownStamp } ?? false
        if current != before || (rewritten && !inGrid) {
            show()
            if inGrid { enterGrid() }
        } else {
            strip.select(index)
            grid.select(index)
            updateTitle()
        }
    }

    private func updateTitle() {
        guard let url = current else { return }
        window?.title = url.lastPathComponent
        var subtitle = "\(index + 1) of \(files.count)"
        if let zoom, !pictureView.isHidden, Kind.of(url) == .image { subtitle += " · \(zoom)%" }
        window?.subtitle = subtitle
    }

    private func enterGrid() {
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

    private func leaveGrid(_ chosen: Int) {
        guard files.indices.contains(chosen) else { return }
        index = chosen
        // The last picture viewed must not flash up while this one loads.
        pictureView.show(nil)
        showOnly(pictureView)
        window?.makeFirstResponder(nil)
        show()
    }

    private func stopVideo() {
        statusObservation = nil
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        endObserver = nil
        playerView.player?.pause()
        playerView.player = nil
        soundName.stringValue = ""
    }

    private func showOnly(_ view: NSView) {
        for candidate in [pictureView, playerView, textView, card, message, grid] as [NSView] {
            candidate.isHidden = candidate !== view
        }
        // The row would only repeat the grid.
        strip.isHidden =
            view === grid || slideshow != nil || !UserDefaults.standard.bool(forKey: "thumbnails")
        content.needsLayout = true
    }

    private func showMessage(_ text: String) {
        message.stringValue = text
        showOnly(message)
        if current == nil {
            window?.title = "Periscope"
            window?.subtitle = ""
        }
    }

    /// Puts the current file on screen: at once with whatever is ready, and in
    /// full once no other change follows.
    private func show() {
        generation += 1
        let generation = generation
        settle?.cancel()
        stopVideo()
        closeScene()
        if !grid.isHidden { showOnly(pictureView) }
        fileWatch?.cancel()
        fileWatch = current.flatMap { watcher($0) }
        shownStamp = current.map(fileStamp) ?? ""
        // Nothing but the pictures coming up should compete with this one.
        loader.prefetch([])

        guard let url = current else {
            details.show([])
            pictureView.show(nil)
            showMessage("No pictures left in this folder.")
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
            card.show(url, symbol: kind.symbol, folder: kind == .folder)
            showOnly(card)
            window?.makeFirstResponder(nil)
            shown = generation
        } else if let ready = loader.quickReady(url) {
            showQuick(ready.picture, ready.complete, generation)
        } else {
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

    private func showQuick(_ picture: Picture, _ complete: Bool, _ generation: Int) {
        if sharp == generation { return }
        if complete {
            present(picture, generation)
            return
        }
        shown = generation
        if !grid.isHidden { return }
        showOnly(pictureView)
        pictureView.show(picture.frames[0].image, preview: true)
        noteTiming("preview")
    }

    private func noteTiming(_ what: String) {
        if ProcessInfo.processInfo.environment["PERISCOPE_TIMING"] != nil {
            let ms = -launched.timeIntervalSinceNow * 1000
            FileHandle.standardError.write(Data("\(what) ready \(Int(ms)) ms after start\n".utf8))
        }
    }

    private func settled(_ generation: Int) {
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

    private func showText(_ url: URL, _ generation: Int) {
        queue.async {
            let text = fileText(url)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == generation, self.grid.isHidden else { return }
                self.textView.show(text)
                self.showOnly(self.textView)
                self.window?.makeFirstResponder(self.textView.text)
            }
        }
    }

    private func closeScene() {
        scene = nil
        pager.isHidden = true
        pictureView.onTurn = nil
        redraw = false
    }

    /// Opens a model or PDF, so that it can be turned or paged through.
    private func openScene(_ url: URL, _ generation: Int) {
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

    private func turn(_ by: Turn) {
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
    private func drawModel() {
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

    private func turnPage(_ by: Int) {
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

    private func loadFull(_ generation: Int) {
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
                    self.showMessage(error.message)
                }
            }
        }
    }

    private func present(_ picture: Picture, _ generation: Int) {
        sharp = generation
        shown = generation
        if !grid.isHidden { return }
        showOnly(pictureView)
        pictureView.show(picture.frames[0].image)
        updateTitle()
        noteTiming("picture")
        if picture.frames.count > 1 { animate(picture, 0, generation) }
    }

    private func play(_ url: URL, _ generation: Int) {
        let item = AVPlayerItem(url: url)
        statusObservation = item.observe(\.status) { [weak self] item, _ in
            guard item.status == .failed else { return }
            DispatchQueue.main.async {
                guard let self, self.generation == generation else { return }
                self.showMessage(
                    "macOS cannot play this format yet.\n\(url.lastPathComponent)")
            }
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
        showOnly(playerView)
        playerView.player?.play()
    }

    /// Has the pictures coming up made ready, mostly in the direction of travel.
    private func readAhead() {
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
            if i != index && Kind.of(files[i]) == .image && !wanted.contains(files[i]) {
                wanted.append(files[i])
            }
        }
        loader.prefetch(wanted)
    }

    private func go(to target: Int) {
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
            if let self, (self.playerView.player?.rate ?? 0) == 0 { self.nextItem(nil) }
        }
        // Nothing but the pictures.
        strip.isHidden = true
        details.isHidden = true
        content.needsLayout = true
    }

    private func stopSlideshow() {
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

    @objc func renameItem(_ sender: Any?) {
        selectFromGrid()
        guard let url = current else { return }
        // Only the name is edited: losing the extension by accident would
        // leave a file that nothing recognises.
        // A folder's dots are part of its name.
        let ext = Kind.of(url) == .folder ? "" : url.pathExtension
        let field = NSTextField(
            string: ext.isEmpty
                ? url.lastPathComponent : url.deletingPathExtension().lastPathComponent)
        field.frame = NSRect(x: 0, y: 0, width: 300, height: 24)
        let alert = NSAlert()
        alert.messageText = "Rename"
        alert.informativeText = ext.isEmpty ? "" : "The extension .\(ext) is kept."
        alert.accessoryView = field
        alert.addButton(withTitle: "Rename")
        alert.addButton(withTitle: "Cancel")
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window!) { [weak self] response in
            let name = field.stringValue
            guard response == .alertFirstButtonReturn, !name.isEmpty, !name.contains("/") else {
                return
            }
            var target = url.deletingLastPathComponent().appendingPathComponent(name)
            if !ext.isEmpty { target = target.appendingPathExtension(ext) }
            do {
                // Refuses to replace another file.
                try FileManager.default.moveItem(at: url, to: target)
                self?.refresh(keep: target)
            } catch {
                NSAlert(error: error).runModal()
            }
        }
    }

    @objc func showShortcuts(_ sender: Any?) {
        let alert = NSAlert()
        alert.messageText = "Keyboard Shortcuts"
        alert.informativeText = """
            ← →   Previous, next
            Home, End   First, last
            G   Grid of thumbnails
            Return, ⌘↑   Open folder, go up
            Page Up, Page Down   Turn PDF pages
            + −, mouse wheel   Zoom
            0, 1   Fit window, actual size
            R, Shift R   Rotate
            F   Full screen
            S   Slideshow
            T, I   Thumbnails, details
            Space   Play or pause, or next picture
            Shift ← →   Skip 5 seconds of video
            M, L   Mute, repeat video
            ⌘E   Export to another format
            ⌘⌫   Move to Trash
            """
        alert.beginSheetModal(for: window!)
    }

    private func seek(_ seconds: Double) {
        guard let player = playerView.player else { return }
        let time = player.currentTime() + CMTime(seconds: seconds, preferredTimescale: 600)
        player.seek(to: max(time, .zero), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    /// In the grid, file commands act on the highlighted file.
    private func selectFromGrid() {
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

    @objc func moveToTrash(_ sender: Any?) {
        selectFromGrid()
        guard let url = current else { return }
        do {
            try FileManager.default.trashItem(at: url, resultingItemURL: nil)
        } catch {
            NSAlert(error: error).beginSheetModal(for: window!)
            return
        }
        let inGrid = !grid.isHidden
        files.remove(at: index)
        setFiles()
        index = min(index, max(files.count - 1, 0))
        show()
        if inGrid { enterGrid() }
    }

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

    @objc func exportItem(_ sender: Any?) {
        selectFromGrid()
        if let url = current { exporter.ask(url) }
    }

    @objc func showInFinder(_ sender: Any?) {
        if let url = current { NSWorkspace.shared.activateFileViewerSelecting([url]) }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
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
        if !grid.isHidden {
            // Arrows and Return belong to the grid.
            switch event.charactersIgnoringModifiers {
            case "g": toggleGrid(nil)
            case "f": window!.toggleFullScreen(nil)
            case "?": showShortcuts(nil)
            default:
                if event.keyCode == 53 {
                    toggleGrid(nil)
                } else if event.keyCode == 117 {
                    moveToTrash(nil)
                } else {
                    return false
                }
            }
            return true
        }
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
            enterFolder(nil)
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

    private let items: [(id: String, label: String, symbol: String, action: Selector)] = [
        ("previous", "Previous", "chevron.left", #selector(previousItem(_:))),
        ("next", "Next", "chevron.right", #selector(nextItem(_:))),
        ("grid", "Grid", "square.grid.2x2", #selector(toggleGrid(_:))),
        ("up", "Folder Above", "arrow.up", #selector(goUp(_:))),
        ("rotate", "Rotate", "rotate.right", #selector(rotateRight(_:))),
        ("export", "Export", "square.and.arrow.up", #selector(exportItem(_:))),
        ("trash", "Move to Trash", "trash", #selector(moveToTrash(_:))),
        (
            "fullscreen", "Full Screen", "arrow.up.left.and.arrow.down.right",
            #selector(fullScreenButton(_:))
        ),
    ]

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [
            .init("previous"), .init("next"), .init("up"), .flexibleSpace, .init("grid"), .init("rotate"),
            .init("export"), .init("trash"), .init("fullscreen"),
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
    /// Exports under way, just above the thumbnails.
    var exports: NSStackView?
    var details: NSView?
    var onDrop: ((URL) -> Void)?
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
