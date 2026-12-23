import AppKit

/// The side panel listing what is known about the file.
final class DetailsView: NSScrollView {
    static let width: CGFloat = 250
    private let stack = NSStackView()

    init() {
        super.init(frame: .zero)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 2
        stack.edgeInsets = NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(stack)
        documentView = document
        hasVerticalScroller = true
        autohidesScrollers = true
        drawsBackground = false
        NSLayoutConstraint.activate([
            document.topAnchor.constraint(equalTo: contentView.topAnchor),
            document.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            document.widthAnchor.constraint(equalTo: contentView.widthAnchor),
            stack.topAnchor.constraint(equalTo: document.topAnchor),
            stack.leadingAnchor.constraint(equalTo: document.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            stack.bottomAnchor.constraint(equalTo: document.bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ rows: [(String, String)]) {
        stack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for (label, value) in rows {
            let title = NSTextField(labelWithString: label)
            title.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
            title.textColor = .secondaryLabelColor
            let text = NSTextField(wrappingLabelWithString: value)
            text.isSelectable = true
            stack.addArrangedSubview(title)
            stack.addArrangedSubview(text)
            stack.setCustomSpacing(10, after: text)
            text.widthAnchor.constraint(lessThanOrEqualToConstant: Self.width - 24).isActive = true
        }
    }
}

private final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}
