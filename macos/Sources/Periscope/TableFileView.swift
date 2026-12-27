import AppKit
import CPeriscope

func taken(_ text: UnsafeMutablePointer<CChar>?) -> String {
    guard let text else { return "" }
    defer { ps_string_free(text) }
    return String(decoding: Data(bytes: text, count: strlen(text)), as: UTF8.self)
}

/// A spreadsheet held open by the core. Read only, so any thread may make one.
final class TableFile: @unchecked Sendable {
    private let handle: OpaquePointer
    let sheets: Int

    init?(_ url: URL) {
        guard let handle = ps_table_open(url.path) else { return nil }
        self.handle = handle
        sheets = ps_table_sheets(handle)
    }

    deinit { ps_table_free(handle) }

    func name(_ sheet: Int) -> String { taken(ps_table_name(handle, sheet)) }
    func rows(_ sheet: Int) -> Int { ps_table_rows(handle, sheet) }
    func columns(_ sheet: Int) -> Int { ps_table_columns(handle, sheet) }
    func cut(_ sheet: Int) -> Bool { ps_table_cut(handle, sheet) != 0 }
    func width(_ sheet: Int, _ column: Int) -> Int { Int(ps_table_width(handle, sheet, column)) }

    /// Each cell's words, and whether it is a number.
    func row(_ sheet: Int, _ row: Int) -> [(String, Bool)] {
        taken(ps_table_row(handle, sheet, row))
            .split(separator: "\t", omittingEmptySubsequences: false)
            .map { cell in
                cell.first == "\u{1}" ? (String(cell.dropFirst()), true) : (String(cell), false)
            }
    }
}

/// What a document looks like set out, as the core writes it.
func documentText(_ url: URL) -> NSAttributedString? {
    guard let pointer = ps_document_rtf(url.path, 0) else { return nil }
    let rtf = taken(pointer)
    guard
        let text = try? NSMutableAttributedString(
            data: Data(rtf.utf8), options: [.documentType: NSAttributedString.DocumentType.rtf],
            documentAttributes: nil)
    else { return nil }
    // The core's colours, traded for ones that follow light and dark.
    let all = NSRange(location: 0, length: text.length)
    text.enumerateAttribute(.foregroundColor, in: all) { value, range, _ in
        let colour = (value as? NSColor)?.usingColorSpace(.sRGB)
        let role: NSColor
        if let c = colour, c.blueComponent > c.redComponent + 0.3 {
            role = .linkColor
        } else if let c = colour, c.redComponent > 0.25 {
            role = .secondaryLabelColor
        } else {
            role = .textColor
        }
        text.addAttribute(.foregroundColor, value: role, range: range)
    }
    // And its fonts, named for Windows, for the system's own.
    text.enumerateAttribute(.font, in: all) { value, range, _ in
        guard let font = value as? NSFont else { return }
        let traits = font.fontDescriptor.symbolicTraits
        let size = font.pointSize * 1.2
        let weight: NSFont.Weight = traits.contains(.bold) ? .bold : .regular
        var own =
            traits.contains(.monoSpace)
            ? NSFont.monospacedSystemFont(ofSize: size, weight: weight)
            : NSFont.systemFont(ofSize: size, weight: weight)
        if traits.contains(.italic) {
            own = NSFontManager.shared.convert(own, toHaveTrait: .italicFontMask)
        }
        text.addAttribute(.font, value: own, range: range)
    }
    return text
}

/// The cells in sight, and the headings, which stay put.
final class CellsView: NSView {
    var onMenu: (() -> NSMenu?)?
    var onMoved: (() -> Void)?
    /// Told of the cell picked; and keys, while editing.
    var onPick: (() -> Void)?
    var onKey: ((NSEvent) -> Bool)?
    /// Cells changed since the table was read.
    var changed: [Place: (String, Bool)] = [:] {
        didSet { (cache, needsDisplay) = ([:], true) }
    }
    /// Empty rows and columns past the end, to type into while editing.
    var room = (rows: 0, columns: 0)

    struct Place: Hashable {
        let sheet: Int
        let row: Int
        let column: Int
    }

    private var table: TableFile?
    private var sheet = 0
    private var rows = 0
    /// Where each column starts, and where the last one ends.
    private var edges: [CGFloat] = [0]
    private var gutter: CGFloat = 40
    private let rowHeight: CGFloat = 22
    private var cache: [Int: [(String, Bool)]] = [:]
    private(set) var offset = CGPoint.zero
    /// Where a drag began and where it is now, as row and column.
    private var from: (Int, Int)?
    private var to: (Int, Int)?

    private let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .regular)

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    var hasPicked: Bool { to != nil }
    private var columns: Int { edges.count - 1 }
    var content: CGSize {
        CGSize(width: gutter + (edges.last ?? 0), height: rowHeight * CGFloat(rows + 1))
    }

    func show(_ table: TableFile?, sheet: Int) {
        self.table = table
        self.sheet = sheet
        rows = (table?.rows(sheet) ?? 0) + room.rows
        cache = [:]
        offset = .zero
        (from, to) = (nil, nil)
        let digit = ("0" as NSString).size(withAttributes: [.font: font]).width
        var at: CGFloat = 0
        edges = [0]
        let held = table?.columns(sheet) ?? 0
        for column in 0..<(held + room.columns) {
            let characters = column < held ? table?.width(sheet, column) ?? 0 : 10
            at += (CGFloat(characters) * digit + 18).rounded()
            edges.append(at)
        }
        gutter = (CGFloat(max(2, String(max(rows, 1)).count)) * digit + 16).rounded()
        needsDisplay = true
        onMoved?()
    }

    func scroll(to point: CGPoint) {
        let size = content
        offset = CGPoint(
            x: max(0, min(point.x, size.width - bounds.width)),
            y: max(0, min(point.y, size.height - bounds.height)))
        needsDisplay = true
        onMoved?()
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        scroll(to: offset)
    }

    override func scrollWheel(with event: NSEvent) {
        let step: CGFloat = event.hasPreciseScrollingDeltas ? 1 : rowHeight
        scroll(
            to: CGPoint(
                x: offset.x - event.scrollingDeltaX * step,
                y: offset.y - event.scrollingDeltaY * step))
    }

    // MARK: Drawing

    private func column(at x: CGFloat) -> Int {
        var low = 0
        var high = columns
        while low < high {
            let middle = (low + high) / 2
            if edges[middle + 1] <= x { low = middle + 1 } else { high = middle }
        }
        return low
    }

    private static func letters(_ column: Int) -> String {
        var n = column
        var name = ""
        while true {
            name = String(UnicodeScalar(UInt8(65 + n % 26))) + name
            if n < 26 { return name }
            n = n / 26 - 1
        }
    }

    private func write(
        _ text: String, in box: CGRect, _ alignment: NSTextAlignment, _ colour: NSColor
    ) {
        let style = NSMutableParagraphStyle()
        style.alignment = alignment
        style.lineBreakMode = .byTruncatingTail
        (text as NSString).draw(
            in: box.insetBy(dx: 7, dy: 3),
            withAttributes: [.font: font, .foregroundColor: colour, .paragraphStyle: style])
    }

    private func words(_ row: Int) -> [(String, Bool)] {
        if let known = cache[row] { return known }
        if cache.count > 500 { cache = [:] }
        var found = table?.row(sheet, row) ?? []
        for (place, value) in changed where place.sheet == sheet && place.row == row {
            while found.count <= place.column { found.append(("", false)) }
            found[place.column] = value
        }
        cache[row] = found
        return found
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.textBackgroundColor.setFill()
        bounds.fill()
        guard table != nil else { return }
        let firstRow = Int(offset.y / rowHeight)
        let lastRow = min(rows, Int((offset.y + bounds.height) / rowHeight) + 1)
        let firstColumn = column(at: offset.x)
        let line = NSColor.gridColor
        let picked = NSColor.selectedContentBackgroundColor.withAlphaComponent(0.28)
        func across(_ column: Int) -> CGFloat { gutter + edges[column] - offset.x }
        func down(_ row: Int) -> CGFloat { rowHeight * CGFloat(row + 1) - offset.y }

        NSGraphicsContext.saveGraphicsState()
        CGRect(
            x: gutter, y: rowHeight, width: bounds.width - gutter,
            height: bounds.height - rowHeight
        ).clip()
        for row in firstRow..<max(firstRow, lastRow) {
            let cells = words(row)
            var column = firstColumn
            while column < columns && across(column) < bounds.width {
                let box = CGRect(
                    x: across(column), y: down(row), width: edges[column + 1] - edges[column],
                    height: rowHeight)
                if let from, let to,
                    (min(from.0, to.0)...max(from.0, to.0)).contains(row),
                    (min(from.1, to.1)...max(from.1, to.1)).contains(column)
                {
                    picked.setFill()
                    box.fill(using: .sourceOver)
                }
                if column < cells.count && !cells[column].0.isEmpty {
                    write(
                        cells[column].0, in: box, cells[column].1 ? .right : .left, .textColor)
                }
                line.setFill()
                CGRect(x: box.maxX - 1, y: box.minY, width: 1, height: rowHeight).fill()
                column += 1
            }
            line.setFill()
            CGRect(
                x: gutter, y: down(row) + rowHeight - 1,
                width: max(0, min((edges.last ?? 0) - offset.x, bounds.width)), height: 1
            ).fill()
        }
        NSGraphicsContext.restoreGraphicsState()

        NSColor.windowBackgroundColor.setFill()
        CGRect(x: 0, y: 0, width: bounds.width, height: rowHeight).fill()
        CGRect(x: 0, y: rowHeight, width: gutter, height: bounds.height - rowHeight).fill()
        NSGraphicsContext.saveGraphicsState()
        CGRect(x: gutter, y: 0, width: bounds.width - gutter, height: rowHeight).clip()
        var column = firstColumn
        while column < columns && across(column) < bounds.width {
            let box = CGRect(
                x: across(column), y: 0, width: edges[column + 1] - edges[column],
                height: rowHeight)
            write(Self.letters(column), in: box, .center, .secondaryLabelColor)
            line.setFill()
            CGRect(x: box.maxX - 1, y: 0, width: 1, height: rowHeight).fill()
            column += 1
        }
        NSGraphicsContext.restoreGraphicsState()
        NSGraphicsContext.saveGraphicsState()
        CGRect(x: 0, y: rowHeight, width: gutter, height: bounds.height - rowHeight).clip()
        for row in firstRow..<max(firstRow, lastRow) {
            let box = CGRect(x: 0, y: down(row), width: gutter, height: rowHeight)
            write(String(row + 1), in: box, .right, .secondaryLabelColor)
            line.setFill()
            CGRect(x: 0, y: box.maxY - 1, width: gutter, height: 1).fill()
        }
        NSGraphicsContext.restoreGraphicsState()
        NSColor.separatorColor.setFill()
        CGRect(x: 0, y: rowHeight - 1, width: bounds.width, height: 1).fill()
        CGRect(x: gutter - 1, y: 0, width: 1, height: bounds.height).fill()
    }

    // MARK: Picking cells

    private func cell(at event: NSEvent) -> (Int, Int)? {
        guard rows > 0, columns > 0 else { return nil }
        let point = convert(event.locationInWindow, from: nil)
        let row = Int((point.y - rowHeight + offset.y) / rowHeight)
        let column = column(at: point.x - gutter + offset.x)
        return (max(0, min(row, rows - 1)), max(0, min(column, columns - 1)))
    }

    private func reveal(_ cell: (Int, Int)) {
        var point = offset
        let top = rowHeight * CGFloat(cell.0)
        point.y = min(top, max(point.y, top + 2 * rowHeight - bounds.height))
        let (left, right) = (edges[cell.1], edges[cell.1 + 1])
        point.x = min(left, max(point.x, right + gutter - bounds.width))
        scroll(to: point)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard let here = cell(at: event) else { return }
        if !event.modifierFlags.contains(.shift) || from == nil { from = here }
        to = here
        needsDisplay = true
        onPick?()
    }

    override func mouseDragged(with event: NSEvent) {
        guard to != nil, let here = cell(at: event) else { return }
        to = here
        reveal(here)
    }

    override func menu(for event: NSEvent) -> NSMenu? { onMenu?() }

    func unpick() {
        (from, to) = (nil, nil)
        needsDisplay = true
    }

    func move(rows down: Int, columns right: Int, stretch: Bool) {
        guard rows > 0, columns > 0 else { return }
        var next = (0, 0)
        if let to {
            next = (
                max(0, min(to.0 + down, rows - 1)), max(0, min(to.1 + right, columns - 1)))
        }
        if !stretch || from == nil { from = next }
        to = next
        reveal(next)
        onPick?()
    }

    /// The sheet's name and the cell the next keys go to.
    var picked: (sheet: String, row: Int, column: Int)? {
        guard let to, let table else { return nil }
        return (table.name(sheet), to.0, to.1)
    }

    func pick(row: Int, column: Int) {
        (from, to) = ((row, column), (row, column))
        reveal((row, column))
        needsDisplay = true
        onPick?()
    }

    /// Shows `text` in a cell of the sheet in sight.
    func setValue(_ row: Int, _ column: Int, _ text: String, number: Bool) {
        changed[Place(sheet: sheet, row: row, column: column)] = (text, number)
    }

    override func keyDown(with event: NSEvent) {
        if onKey?(event) != true { super.keyDown(with: event) }
    }

    func scroll(rows count: Int) {
        scroll(to: CGPoint(x: offset.x, y: offset.y + CGFloat(count) * rowHeight))
    }

    func scrollPage(_ way: CGFloat) {
        scroll(to: CGPoint(x: offset.x, y: offset.y + way * bounds.height * 0.9))
    }

    func scrollToEnd(_ end: Bool) {
        scroll(to: CGPoint(x: offset.x, y: end ? content.height : 0))
    }

    override func selectAll(_ sender: Any?) {
        guard rows > 0, columns > 0 else { return }
        (from, to) = ((0, 0), (rows - 1, columns - 1))
        needsDisplay = true
    }

    /// The picked cells with tabs between; with none picked, the file.
    @objc func copy(_ sender: Any?) {
        guard let from, let to else {
            nextResponder?.tryToPerform(#selector(NSText.copy(_:)), with: sender)
            return
        }
        var out = ""
        let many = from.0 != to.0
        for row in min(from.0, to.0)...max(from.0, to.0) {
            let cells = words(row)
            out += (min(from.1, to.1)...max(from.1, to.1))
                .map { $0 < cells.count ? cells[$0].0 : "" }
                .joined(separator: "\t")
            if many { out += "\n" }
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(out, forType: .string)
    }
}

/// The grid with its scroll bars, sheet tabs and any notice.
final class TableFileView: NSView {
    let cells = CellsView()
    private let across = NSScroller(frame: NSRect(x: 0, y: 0, width: 100, height: 16))
    private let down = NSScroller(frame: NSRect(x: 0, y: 0, width: 16, height: 100))
    private let tabs = NSSegmentedControl()
    private let notice = NSTextField(labelWithString: "")
    private var table: TableFile?

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        notice.textColor = .secondaryLabelColor
        notice.alignment = .right
        tabs.target = self
        tabs.action = #selector(tabbed(_:))
        tabs.segmentStyle = .texturedRounded
        for scroller in [across, down] {
            scroller.scrollerStyle = .legacy
            scroller.isEnabled = true
            scroller.target = self
            scroller.action = #selector(scrolled(_:))
        }
        for view in [cells, across, down, tabs, notice] as [NSView] { addSubview(view) }
        cells.onMoved = { [weak self] in self?.bars() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ table: TableFile?, at: Int = 0) {
        self.table = table
        cells.changed = [:]
        let count = table?.sheets ?? 0
        tabs.segmentCount = count > 1 ? count : 0
        for sheet in 0..<tabs.segmentCount {
            tabs.setLabel(table?.name(sheet) ?? "", forSegment: sheet)
            tabs.setWidth(0, forSegment: sheet)
        }
        if count > 1 { tabs.selectedSegment = at }
        sheet(at)
    }

    private func sheet(_ index: Int) {
        cells.show(table, sheet: index)
        let cut = table?.cut(index) ?? false
        notice.stringValue =
            cut
            ? "Only the start of this sheet is shown"
            : table != nil && table?.rows(index) == 0 ? "This sheet is empty" : ""
        needsLayout = true
        cells.onPick?()
    }

    @objc private func tabbed(_ sender: Any?) {
        sheet(tabs.selectedSegment)
        window?.makeFirstResponder(cells)
    }

    override func layout() {
        super.layout()
        let bar: CGFloat = 15
        let foot: CGFloat = tabs.segmentCount > 0 || !notice.stringValue.isEmpty ? 30 : 0
        let height = max(0, bounds.height - foot)
        let size = cells.content
        let wide = size.width > bounds.width
        let tall = size.height > height - (wide ? bar : 0)
        across.isHidden = !wide
        down.isHidden = !tall
        let inner = NSSize(
            width: bounds.width - (tall ? bar : 0), height: height - (wide ? bar : 0))
        cells.frame = NSRect(origin: .zero, size: inner)
        across.frame = NSRect(x: 0, y: inner.height, width: inner.width, height: bar)
        down.frame = NSRect(x: inner.width, y: 0, width: bar, height: inner.height)
        tabs.sizeToFit()
        tabs.setFrameOrigin(NSPoint(x: 8, y: height + 3))
        notice.frame = NSRect(x: bounds.width - 320, y: height + 6, width: 312, height: 18)
        tabs.isHidden = tabs.segmentCount == 0
        notice.isHidden = notice.stringValue.isEmpty
        bars()
    }

    private func bars() {
        let size = cells.content
        let spare = CGSize(
            width: size.width - cells.bounds.width, height: size.height - cells.bounds.height)
        across.knobProportion = min(1, cells.bounds.width / max(size.width, 1))
        down.knobProportion = max(0.03, min(1, cells.bounds.height / max(size.height, 1)))
        across.doubleValue = spare.width > 0 ? cells.offset.x / spare.width : 0
        down.doubleValue = spare.height > 0 ? cells.offset.y / spare.height : 0
    }

    @objc private func scrolled(_ sender: NSScroller) {
        let horizontal = sender === across
        let size = cells.content
        let spare =
            horizontal
            ? size.width - cells.bounds.width : size.height - cells.bounds.height
        var at = horizontal ? cells.offset.x : cells.offset.y
        let page = (horizontal ? cells.bounds.width : cells.bounds.height) * 0.9
        switch sender.hitPart {
        case .decrementPage: at -= page
        case .incrementPage: at += page
        default: at = CGFloat(sender.doubleValue) * spare
        }
        cells.scroll(
            to: CGPoint(
                x: horizontal ? at : cells.offset.x, y: horizontal ? cells.offset.y : at))
    }
}
