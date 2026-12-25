import AppKit

/// The folder's thumbnails: a row under the picture, or a grid that replaces it.
final class Strip: NSScrollView, NSCollectionViewDataSource, NSCollectionViewDelegate {
    static let height: CGFloat = 88

    /// A click in the row, or a double click or Return in the grid.
    var onChoose: ((Int) -> Void)?
    var onMenu: (() -> NSMenu?)?
    /// A right click where no file is.
    var onFolderMenu: (() -> NSMenu?)?
    private let grid = ThumbnailView()
    private let isGrid: Bool
    private let loader: Loader
    private var files: [URL] = []
    private let cache = NSCache<NSURL, Thumbnail>()
    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = max(2, ProcessInfo.processInfo.activeProcessorCount / 2)
        queue.qualityOfService = .utility
        return queue
    }()

    init(loader: Loader, asGrid: Bool = false) {
        self.loader = loader
        isGrid = asGrid
        super.init(frame: NSRect(x: 0, y: 0, width: 1100, height: Self.height))
        let layout = NSCollectionViewFlowLayout()
        layout.scrollDirection = asGrid ? .vertical : .horizontal
        layout.itemSize =
            asGrid ? NSSize(width: 184, height: 144) : NSSize(width: 96, height: 66)
        layout.minimumLineSpacing = asGrid ? 12 : 6
        let margin: CGFloat = asGrid ? 12 : 6
        layout.sectionInset = NSEdgeInsets(top: margin, left: 8, bottom: margin, right: 8)
        grid.collectionViewLayout = layout
        grid.dataSource = self
        grid.delegate = self
        grid.isSelectable = true
        grid.allowsMultipleSelection = asGrid
        grid.onMenu = { [weak self] index in
            guard let self else { return nil }
            // Within a longer highlight the commands are for all of it.
            if let index, !self.selection.contains(index) {
                self.select(index, scroll: false)
                if !asGrid { self.onChoose?(index) }
            }
            return index == nil ? self.onFolderMenu?() : self.onMenu?()
        }
        grid.backgroundColors = [.clear]
        grid.register(Cell.self, forItemWithIdentifier: Cell.id)
        grid.frame = bounds
        documentView = grid
        grid.onOpen = { [weak self] in
            if let self, let index = self.selected { self.onChoose?(index) }
        }
        hasHorizontalScroller = !asGrid
        hasVerticalScroller = asGrid
        autohidesScrollers = true
        scrollerStyle = .overlay
        drawsBackground = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setFiles(_ newFiles: [URL]) {
        files = newFiles
        grid.reloadData()
    }

    /// Draws again any thumbnail in view whose file has been written to.
    func revalidate() {
        let stale = grid.indexPathsForVisibleItems().filter {
            guard files.indices.contains($0.item) else { return false }
            let url = files[$0.item]
            guard let known = cache.object(forKey: url as NSURL) else { return false }
            return known.stamp != fileStamp(url)
        }
        if !stale.isEmpty { grid.reloadItems(at: stale) }
    }

    var selection: [Int] { grid.selectionIndexPaths.map(\.item).sorted() }
    var selected: Int? { selection.first }

    func highlight(_ indexes: [Int]) {
        grid.selectionIndexPaths = Set(indexes.map { IndexPath(item: $0, section: 0) })
    }

    func select(_ index: Int, scroll: Bool = true) {
        guard files.indices.contains(index) else { return }
        let path = IndexPath(item: index, section: 0)
        grid.layoutSubtreeIfNeeded()
        grid.selectionIndexPaths = [path]
        if !scroll { return }
        grid.scrollToItems(
            at: [path], scrollPosition: isGrid ? .centeredVertically : .centeredHorizontally)
    }

    /// Gives the grid the keyboard, so arrows move about it.
    func takeFocus() {
        window?.makeFirstResponder(grid)
    }

    func collectionView(_ view: NSCollectionView, numberOfItemsInSection section: Int) -> Int {
        files.count
    }

    func collectionView(
        _ view: NSCollectionView, itemForRepresentedObjectAt indexPath: IndexPath
    ) -> NSCollectionViewItem {
        let item = view.makeItem(withIdentifier: Cell.id, for: indexPath)
        guard let cell = item as? Cell else { return item }
        let url = files[indexPath.item]
        cell.url = url
        // Whatever the cell showed before is out of sight now.
        cell.job?.cancel()
        cell.job = nil
        cell.view.toolTip = url.lastPathComponent
        let kind = Kind.of(url)
        // The row of thumbnails names only what a picture does not show.
        cell.name.stringValue = url.lastPathComponent
        cell.name.isHidden = !isGrid && kind == .image
        let stamp = fileStamp(url)
        let drawn = kind == .image || kind == .video
        let known = drawn ? cache.object(forKey: url as NSURL) : nil
        cell.name.font = .systemFont(ofSize: isGrid ? 12 : 10)
        cell.picture.image = known?.image ?? fileIcon(url)
        if drawn && known?.stamp != stamp {
            let job = BlockOperation { [loader, weak self, weak cell] in
                guard let image = loader.thumbnail(url, size: 192) else {
                    // An icon alone does not say which file it is.
                    DispatchQueue.main.async {
                        if cell?.url == url { cell?.name.isHidden = false }
                    }
                    return
                }
                let thumbnail = NSImage(cgImage: image, size: .zero)
                DispatchQueue.main.async {
                    self?.cache.setObject(
                        Thumbnail(thumbnail, stamp: stamp), forKey: url as NSURL)
                    // The cell may have been reused for another file meanwhile.
                    if cell?.url == url { cell?.picture.image = thumbnail }
                }
            }
            cell.job = job
            queue.addOperation(job)
        }
        return cell
    }

    func collectionView(_ view: NSCollectionView, didSelectItemsAt paths: Set<IndexPath>) {
        // In the grid a click only highlights; opening takes a second one.
        if !isGrid, let first = paths.first { onChoose?(first.item) }
    }
}

private final class Thumbnail {
    let image: NSImage
    let stamp: String

    init(_ image: NSImage, stamp: String) {
        self.image = image
        self.stamp = stamp
    }
}

/// Reports double clicks.
private final class ThumbnailView: NSCollectionView {
    var onOpen: (() -> Void)?
    var onMenu: ((Int?) -> NSMenu?)?

    override func menu(for event: NSEvent) -> NSMenu? {
        onMenu?(indexPathForItem(at: convert(event.locationInWindow, from: nil))?.item)
    }

    override func mouseDown(with event: NSEvent) {
        super.mouseDown(with: event)
        if event.clickCount == 2 { onOpen?() }
    }
}

private final class Cell: NSCollectionViewItem {
    static let id = NSUserInterfaceItemIdentifier("thumbnail")
    let picture = NSImageView()
    let name = NSTextField(labelWithString: "")
    var url: URL?
    /// Making this cell's thumbnail.
    var job: Operation?

    override func loadView() {
        view = NSView()
        view.wantsLayer = true
        view.layer?.cornerRadius = 6
        picture.imageScaling = .scaleProportionallyUpOrDown
        picture.translatesAutoresizingMaskIntoConstraints = false
        name.font = .systemFont(ofSize: 10)
        name.alignment = .center
        name.lineBreakMode = .byTruncatingMiddle
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        // A hidden name gives its room to the picture.
        let both = NSStackView(views: [picture, name])
        both.orientation = .vertical
        both.spacing = 2
        both.distribution = .fill
        picture.setContentHuggingPriority(.defaultLow, for: .vertical)
        both.translatesAutoresizingMaskIntoConstraints = false
        picture.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        picture.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.addSubview(both)
        NSLayoutConstraint.activate([
            both.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 4),
            both.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -4),
            both.topAnchor.constraint(equalTo: view.topAnchor, constant: 4),
            both.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -4),
        ])
    }

    override var isSelected: Bool {
        didSet {
            view.layer?.backgroundColor =
                isSelected ? NSColor.selectedContentBackgroundColor.cgColor : nil
            name.textColor = isSelected ? .alternateSelectedControlTextColor : .labelColor
        }
    }
}
