import AppKit

/// Every key, in groups, in a window that can stay open beside the viewer.
final class ShortcutsWindow: NSWindowController {
    private static let left: [(String, [(String, String)])] = [
        (
            "Looking Around",
            [
                ("← →", "Previous and next file"),
                ("Home, End", "First and last file"),
                ("G", "All files as a grid"),
                ("⌘1, ⌘4", "Grid, gallery"),
                ("⌘↓", "Open a folder"),
                ("⌘↑", "Enclosing folder"),
                ("⌘[, ⌘]", "Back and forward"),
                ("⌘O", "Open a file or a folder"),
                ("⇧⌘G", "Go to a folder by its path"),
                ("⌘F, ⌘G", "Find by name, find next"),
            ]
        ),
        (
            "Video and Sound",
            [
                ("Space", "Play or pause"),
                ("⇧← ⇧→", "Skip 5 seconds"),
                ("M, L", "Mute, repeat"),
            ]
        ),
    ]
    private static let right: [(String, [(String, String)])] = [
        (
            "Viewing",
            [
                ("+ −, pinch", "Zoom"),
                ("0, 1", "Fit the window, actual size"),
                ("R, ⇧R", "Rotate right and left"),
                ("F", "Full screen"),
                ("S", "Slideshow"),
                ("⌥⌘U", "Source of a document or sheet"),
                ("⇧⌘E", "Edit a document or sheet"),
                ("Page Up, Page Down", "Turn pages"),
                ("⌘I or I", "Details"),
                ("T", "Row of thumbnails"),
            ]
        ),
        (
            "Files",
            [
                ("⌥⌘O", "Open in the default app"),
                ("⌘E", "Export to another format"),
                ("⌘C, ⌘V, ⌥⌘V", "Copy, paste, move here"),
                ("⌥⌘C", "Copy the path"),
                ("⌘D, ⌃⌘A", "Duplicate, make alias"),
                ("Return", "Rename"),
                ("⇧⌘N", "New folder"),
                ("⌘⌫, ⌥⌘⌫", "Move to Trash, delete for good"),
                ("⌘Z, ⇧⌘Z", "Undo, redo"),
                ("⇧⌘.", "Hidden files"),
            ]
        ),
    ]

    init() {
        let window = NSPanel(
            contentRect: .zero, styleMask: [.titled, .closable], backing: .buffered, defer: true)
        window.title = "Keyboard Shortcuts"
        window.isReleasedWhenClosed = false
        super.init(window: window)
        let columns = NSStackView(views: [Self.column(Self.left), Self.column(Self.right)])
        columns.alignment = .top
        columns.spacing = 40
        columns.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 24, right: 24)
        window.contentView = columns
        window.setContentSize(columns.fittingSize)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private static func column(_ groups: [(String, [(String, String)])]) -> NSView {
        let column = NSStackView()
        column.orientation = .vertical
        column.alignment = .leading
        column.spacing = 8
        for (title, keys) in groups {
            let heading = NSTextField(labelWithString: title)
            heading.font = .boldSystemFont(ofSize: 13)
            column.addArrangedSubview(heading)
            let rows = keys.map { keys, what -> [NSView] in
                let key = NSTextField(labelWithString: keys)
                key.textColor = .secondaryLabelColor
                return [NSTextField(labelWithString: what), key]
            }
            let table = NSGridView(views: rows)
            table.rowSpacing = 6
            table.columnSpacing = 24
            table.column(at: 0).width = 200
            table.column(at: 1).width = 130
            column.addArrangedSubview(table)
            column.setCustomSpacing(22, after: table)
        }
        // Takes up the height that the other column has more of.
        column.addArrangedSubview(NSView())
        return column
    }

    func present(over parent: NSWindow?) {
        if let parent, let window, !window.isVisible {
            let size = window.frame.size
            window.setFrameOrigin(
                NSPoint(x: parent.frame.midX - size.width / 2, y: parent.frame.midY - size.height / 2))
        }
        showWindow(nil)
        window?.makeKeyAndOrderFront(nil)
    }

    override func cancelOperation(_ sender: Any?) { close() }
}
