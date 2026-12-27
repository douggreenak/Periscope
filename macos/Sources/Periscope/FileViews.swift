import AppKit
import CPeriscope
import UniformTypeIdentifiers

/// What stands in for a picture: a file's icon and name, a welcome, or what is
/// wrong, with buttons for what can be done about it.
final class CardView: NSView {
    private let icon = NSImageView()
    private let title = NSTextField(wrappingLabelWithString: "")
    private let detail = NSTextField(wrappingLabelWithString: "")
    private let progress = NSProgressIndicator()
    private let buttons = NSStackView()
    /// What the buttons act on; the app takes what this does not know.
    weak var target: NSObject?

    init() {
        super.init(frame: .zero)
        icon.symbolConfiguration = .init(pointSize: 64, weight: .light)
        icon.contentTintColor = .secondaryLabelColor
        icon.imageScaling = .scaleProportionallyUpOrDown
        title.alignment = .center
        title.font = .boldSystemFont(ofSize: 20)
        detail.alignment = .center
        detail.textColor = .secondaryLabelColor
        detail.font = .systemFont(ofSize: 13)
        progress.isIndeterminate = false
        progress.maxValue = 1
        buttons.spacing = 10
        // Only as wide as they are, to be in the middle.
        buttons.setHuggingPriority(.required, for: .horizontal)
        let stack = NSStackView(views: [icon, title, detail, progress, buttons])
        stack.orientation = .vertical
        stack.spacing = 12
        stack.setCustomSpacing(18, after: detail)
        stack.setCustomSpacing(18, after: progress)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -40),
            detail.widthAnchor.constraint(lessThanOrEqualToConstant: 440),
            progress.widthAnchor.constraint(equalToConstant: 280),
            icon.widthAnchor.constraint(equalToConstant: 112),
            icon.heightAnchor.constraint(equalToConstant: 112),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// How much of a wait is over, or nil when there is none.
    var part: Double? {
        didSet {
            progress.isHidden = part == nil
            progress.doubleValue = part ?? 0
        }
    }

    func show(
        _ image: NSImage?, _ heading: String, _ text: String = "",
        choices: [(title: String, action: Selector)] = []
    ) {
        icon.image = image
        title.stringValue = heading
        detail.stringValue = text
        detail.isHidden = text.isEmpty
        part = nil
        buttons.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for (index, choice) in choices.enumerated() {
            let known = target?.responds(to: choice.action) ?? false
            let button = NSButton(
                title: choice.title, target: known ? target : nil, action: choice.action)
            button.bezelStyle = .rounded
            button.controlSize = .large
            // The keys belong to the viewer.
            button.refusesFirstResponder = true
            if index == 0 { button.bezelColor = .controlAccentColor }
            buttons.addArrangedSubview(button)
        }
        buttons.isHidden = choices.isEmpty
    }

    static func symbol(_ name: String) -> NSImage? {
        NSImage(systemSymbolName: name, accessibilityDescription: nil)
    }
}

/// The icon Finder has for a file. By its type, as asking for each file is slow
/// on a network; folders and apps have their own.
func fileIcon(_ url: URL) -> NSImage {
    let ext = url.pathExtension
    let icon =
        if Kind.of(url) != .folder, !ext.isEmpty, let type = UTType(filenameExtension: ext) {
            NSWorkspace.shared.icon(for: type)
        } else {
            NSWorkspace.shared.icon(forFile: url.path)
        }
    // Otherwise it is made for a menu.
    icon.size = NSSize(width: 256, height: 256)
    return icon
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

    /// Whether a document is shown set out, kept to a readable width.
    private var setOut = false

    func show(_ string: String) {
        setOut = false
        // Its own attributes, or a document's spacing would stay on.
        text.textStorage?.setAttributedString(
            NSAttributedString(
                string: string,
                attributes: [
                    .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .regular),
                    .foregroundColor: NSColor.textColor,
                ]))
        margins()
        // Back to the top, whatever the last file was scrolled to.
        text.scroll(.zero)
    }

    func show(_ document: NSAttributedString) {
        setOut = true
        text.textStorage?.setAttributedString(document)
        margins()
        text.scroll(.zero)
    }

    private func margins() {
        let side = setOut ? max(24, (bounds.width - 760) / 2) : 12
        text.textContainerInset = NSSize(width: side, height: setOut ? 24 : 10)
    }

    override func layout() {
        super.layout()
        margins()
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
