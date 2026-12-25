import AppKit
import CPeriscope

/// A file without a picture: its icon and name, and for a folder a way in.
final class CardView: NSView {
    private let icon = NSImageView()
    private let name = NSTextField(wrappingLabelWithString: "")
    let enter = NSButton(title: "Open", target: nil, action: nil)

    init() {
        super.init(frame: .zero)
        icon.symbolConfiguration = .init(pointSize: 64, weight: .light)
        icon.contentTintColor = .secondaryLabelColor
        name.alignment = .center
        name.font = .boldSystemFont(ofSize: 18)
        enter.bezelStyle = .rounded
        let stack = NSStackView(views: [icon, name, enter])
        stack.orientation = .vertical
        stack.spacing = 14
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -40),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ url: URL, symbol: String, folder: Bool) {
        icon.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        name.stringValue = url.lastPathComponent
        enter.isHidden = !folder
    }
}

/// Text to read, select and copy.
final class TextFileView: NSView, NSTextViewDelegate {
    var onMenu: (() -> NSMenu?)?

    /// The file's commands follow those of the text.
    func textView(_ view: NSTextView, menu: NSMenu, for event: NSEvent, at index: Int) -> NSMenu? {
        guard let ours = onMenu?() else { return menu }
        let copy = NSMenuItem(title: "Copy Text", action: #selector(NSText.copy(_:)), keyEquivalent: "")
        copy.target = view
        copy.isEnabled = view.selectedRange().length > 0
        ours.insertItem(copy, at: 0)
        ours.insertItem(.separator(), at: 1)
        return ours
    }

    private let scroll = NSTextView.scrollableTextView()
    var text: NSTextView { scroll.documentView as! NSTextView }

    init() {
        super.init(frame: .zero)
        text.isEditable = false
        text.delegate = self
        text.isRichText = false
        text.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        text.textContainerInset = NSSize(width: 12, height: 10)
        scroll.autoresizingMask = [.width, .height]
        addSubview(scroll)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ string: String) {
        text.string = string
        text.textColor = .textColor
        // Back to the top, whatever the last file was scrolled to.
        text.scroll(.zero)
    }
}

/// The page buttons of a PDF.
final class Pager: NSVisualEffectView {
    private let label = NSTextField(labelWithString: "")
    let back = NSButton()
    let forward = NSButton()

    init() {
        super.init(frame: .zero)
        material = .hudWindow
        state = .active
        wantsLayer = true
        layer?.cornerRadius = 8
        for (button, symbol, help) in [
            (back, "chevron.left", "Previous page"), (forward, "chevron.right", "Next page"),
        ] {
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: help)
            button.isBordered = false
            button.toolTip = help
        }
        let stack = NSStackView(views: [back, label, forward])
        stack.spacing = 14
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 14, bottom: 8, right: 14)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(page: Int, of pages: Int) {
        label.stringValue = "\(page + 1) of \(pages)"
    }
}

/// What to show for a file with no picture and nothing to play.
func fileText(_ url: URL) -> String {
    guard let text = ps_text(url.path) else { return "" }
    defer { ps_string_free(text) }
    return String(decoding: Data(bytes: text, count: strlen(text)), as: UTF8.self)
}

/// A 3D model or PDF held open. All drawing goes through one queue.
final class Scene: @unchecked Sendable {
    private let handle: OpaquePointer
    let queue = DispatchQueue(label: "scene", qos: .userInitiated)
    let pages: Int

    /// Whether the file is one that can be turned or paged through.
    static func isFor(_ url: URL) -> Bool { ps_scene_is_for(url.path) != 0 }

    init?(_ url: URL) {
        guard let handle = ps_scene_open(url.path) else { return nil }
        self.handle = handle
        pages = ps_scene_pages(handle)
    }

    deinit { ps_scene_free(handle) }

    /// Call on `queue`.
    func page(_ index: Int) -> CGImage? {
        cgImage(ps_scene_page(handle, index, 2400, 0))
    }

    /// A model as turned; call on `queue`.
    func view(yaw: Float, pitch: Float, zoom: Float, width: Int, height: Int) -> CGImage? {
        cgImage(ps_scene_view(handle, yaw, pitch, zoom, UInt32(width), UInt32(height), 0))
    }
}
