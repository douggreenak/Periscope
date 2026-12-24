import AppKit

/// What the mouse asks of a 3D model.
enum Turn {
    case drag(CGFloat, CGFloat)
    case zoom(CGFloat)
}

/// Shows one picture with the system's own scrolling, pinch zoom and momentum.
final class PictureView: NSScrollView {
    private let surface = SurfaceView()
    private var image: CGImage?
    private var turns = 0
    private var fitted = true
    /// A stand-in for a larger picture, so it may be drawn bigger than it is.
    private var isPreview = false
    /// Told the zoom, in percent of actual size, when it changes.
    var onZoom: ((Int?) -> Void)?
    /// Set while a model is shown: the mouse then turns it.
    var onTurn: ((Turn) -> Void)?

    private func reportZoom() {
        let known = image != nil && !isPreview
        onZoom?(known ? Int((magnification / actualScale * 100).rounded()) : nil)
    }

    init() {
        super.init(frame: .zero)
        contentView = CenteringClipView()
        documentView = surface
        allowsMagnification = true
        hasHorizontalScroller = true
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        backgroundColor = .windowBackgroundColor
        NotificationCenter.default.addObserver(
            forName: NSScrollView.willStartLiveMagnifyNotification, object: self, queue: .main
        ) { [weak self] _ in self?.fitted = false }
        NotificationCenter.default.addObserver(
            forName: NSScrollView.didEndLiveMagnifyNotification, object: self, queue: .main
        ) { [weak self] _ in self?.reportZoom() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Points per picture pixel at 100%.
    private var actualScale: CGFloat { 1 / (window?.backingScaleFactor ?? 1) }

    func show(_ newImage: CGImage?, preview: Bool = false) {
        image = newImage
        isPreview = preview
        turns = 0
        fitted = true
        layoutImage()
    }

    /// Swaps pixels without moving the view: animation frames.
    func setFrame(_ newImage: CGImage) {
        image = newImage
        surface.layer?.contents = newImage
    }

    private func layoutImage() {
        surface.layer?.contents = image
        guard let image else {
            surface.setFrameSize(.zero)
            reportZoom()
            return
        }
        // The layer is turned, so the view takes the turned size.
        let size = NSSize(width: image.width, height: image.height)
        let turned = turns % 2 == 1
        surface.setFrameSize(turned ? NSSize(width: size.height, height: size.width) : size)
        surface.layer?.contents = turns == 0 ? image : rotated(image, turns: turns)
        minMagnification = min(fitScale, actualScale)
        maxMagnification = max(32 * actualScale, fitScale)
        if fitted { fit() }
    }

    private var fitScale: CGFloat {
        let size = surface.frame.size
        guard size.width > 0, size.height > 0 else { return 1 }
        // Small pictures stay at their real size.
        let fit = min(frame.width / size.width, frame.height / size.height)
        return isPreview ? fit : min(fit, actualScale)
    }

    func fit() {
        fitted = true
        minMagnification = min(fitScale, actualScale)
        magnification = fitScale
        reportZoom()
    }

    func actualSize() {
        fitted = false
        zoom(to: actualScale)
    }

    func zoom(by factor: CGFloat) {
        fitted = false
        zoom(to: magnification * factor)
    }

    private func zoom(to scale: CGFloat) {
        let centre = NSPoint(x: contentView.bounds.midX, y: contentView.bounds.midY)
        setMagnification(min(max(scale, minMagnification), maxMagnification), centeredAt: centre)
        reportZoom()
    }

    func rotate(clockwise: Bool) {
        turns = (turns + (clockwise ? 1 : 3)) % 4
        fitted = true
        layoutImage()
    }

    private func rotated(_ image: CGImage, turns: Int) -> CGImage? {
        let turned = turns % 2 == 1
        let width = turned ? image.height : image.width
        let height = turned ? image.width : image.height
        guard
            let context = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return image }
        context.translateBy(x: CGFloat(width) / 2, y: CGFloat(height) / 2)
        context.rotate(by: -CGFloat(turns) * .pi / 2)
        context.draw(
            image,
            in: CGRect(
                x: -image.width / 2, y: -image.height / 2, width: image.width, height: image.height))
        return context.makeImage()
    }

    override func layout() {
        super.layout()
        if fitted, image != nil { fit() }
    }

    override func magnify(with event: NSEvent) {
        if let onTurn {
            onTurn(.zoom(1 + event.magnification))
        } else {
            super.magnify(with: event)
        }
    }

    /// A mouse wheel zooms; a trackpad scrolls and pinches as usual.
    override func scrollWheel(with event: NSEvent) {
        if let onTurn {
            let step: CGFloat = event.hasPreciseScrollingDeltas ? 0.01 : 0.18
            onTurn(.zoom(exp(event.scrollingDeltaY * step)))
        } else if event.hasPreciseScrollingDeltas {
            super.scrollWheel(with: event)
        } else if event.scrollingDeltaY != 0 {
            fitted = false
            let point = contentView.convert(event.locationInWindow, from: nil)
            let scale = magnification * (event.scrollingDeltaY > 0 ? 1.2 : 1 / 1.2)
            setMagnification(min(max(scale, minMagnification), maxMagnification), centeredAt: point)
            reportZoom()
        }
    }
}

private final class SurfaceView: NSView {
    override var wantsUpdateLayer: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .resize
        layer?.minificationFilter = .trilinear
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func mouseDragged(with event: NSEvent) {
        guard let scroll = enclosingScrollView else { return }
        if let turn = (scroll as? PictureView)?.onTurn {
            turn(.drag(event.deltaX, event.deltaY))
            return
        }
        let clip = scroll.contentView
        var origin = clip.bounds.origin
        origin.x -= event.deltaX / scroll.magnification
        origin.y += event.deltaY / scroll.magnification
        clip.scroll(to: clip.constrainBoundsRect(NSRect(origin: origin, size: clip.bounds.size)).origin)
        scroll.reflectScrolledClipView(clip)
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { window?.toggleFullScreen(nil) }
    }
}

/// Keeps a picture smaller than the window in the middle.
private final class CenteringClipView: NSClipView {
    override func constrainBoundsRect(_ proposed: NSRect) -> NSRect {
        var rect = super.constrainBoundsRect(proposed)
        guard let document = documentView else { return rect }
        if rect.width > document.frame.width {
            rect.origin.x = (document.frame.width - rect.width) / 2
        }
        if rect.height > document.frame.height {
            rect.origin.y = (document.frame.height - rect.height) / 2
        }
        return rect
    }
}
