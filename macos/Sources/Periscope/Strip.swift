import AppKit

/// The row of thumbnails under the picture.
final class Strip: NSScrollView, NSCollectionViewDataSource, NSCollectionViewDelegate {
    static let height: CGFloat = 88

    var onChoose: ((Int) -> Void)?
    private let grid = NSCollectionView()
    private let loader: Loader
    private var files: [URL] = []
    private let cache = NSCache<NSURL, NSImage>()
    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 2
        queue.qualityOfService = .utility
        return queue
    }()

    init(loader: Loader) {
        self.loader = loader
        super.init(frame: NSRect(x: 0, y: 0, width: 1100, height: Self.height))
        let layout = NSCollectionViewFlowLayout()
        layout.scrollDirection = .horizontal
        layout.itemSize = NSSize(width: 96, height: 66)
        layout.minimumLineSpacing = 6
        layout.sectionInset = NSEdgeInsets(top: 6, left: 8, bottom: 6, right: 8)
        grid.collectionViewLayout = layout
        grid.dataSource = self
        grid.delegate = self
        grid.isSelectable = true
        grid.backgroundColors = [.clear]
        grid.register(Cell.self, forItemWithIdentifier: Cell.id)
        grid.frame = bounds
        documentView = grid
        hasHorizontalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        drawsBackground = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setFiles(_ newFiles: [URL]) {
        files = newFiles
        grid.reloadData()
    }

    func select(_ index: Int) {
        guard files.indices.contains(index) else { return }
        let path = IndexPath(item: index, section: 0)
        grid.layoutSubtreeIfNeeded()
        grid.selectionIndexPaths = [path]
        grid.scrollToItems(at: [path], scrollPosition: .centeredHorizontally)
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
        cell.view.toolTip = url.lastPathComponent
        let video = Kind.of(url) == .video
        let symbol = video ? "play.rectangle" : "photo"
        cell.picture.image =
            cache.object(forKey: url as NSURL)
            ?? NSImage(systemSymbolName: symbol, accessibilityDescription: url.lastPathComponent)
        if !video && cache.object(forKey: url as NSURL) == nil {
            queue.addOperation { [loader, weak self, weak cell] in
                guard let image = loader.thumbnail(url, size: 192) else { return }
                let thumbnail = NSImage(cgImage: image, size: .zero)
                DispatchQueue.main.async {
                    self?.cache.setObject(thumbnail, forKey: url as NSURL)
                    // The cell may have been reused for another file meanwhile.
                    if cell?.url == url { cell?.picture.image = thumbnail }
                }
            }
        }
        return cell
    }

    func collectionView(_ view: NSCollectionView, didSelectItemsAt paths: Set<IndexPath>) {
        if let first = paths.first { onChoose?(first.item) }
    }
}

private final class Cell: NSCollectionViewItem {
    static let id = NSUserInterfaceItemIdentifier("thumbnail")
    let picture = NSImageView()
    var url: URL?

    override func loadView() {
        view = NSView()
        view.wantsLayer = true
        view.layer?.cornerRadius = 6
        picture.imageScaling = .scaleProportionallyUpOrDown
        picture.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(picture)
        NSLayoutConstraint.activate([
            picture.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 4),
            picture.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -4),
            picture.topAnchor.constraint(equalTo: view.topAnchor, constant: 4),
            picture.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -4),
        ])
    }

    override var isSelected: Bool {
        didSet {
            view.layer?.backgroundColor =
                isSelected ? NSColor.selectedContentBackgroundColor.cgColor : nil
        }
    }
}
