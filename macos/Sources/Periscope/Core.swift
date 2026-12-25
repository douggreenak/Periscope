import AVFoundation
import CPeriscope
import CoreGraphics
import Foundation
import ImageIO

enum Kind: Int32 {
    case other = 0, image = 1, video = 2, audio = 3, text = 4, folder = 5

    static func of(_ url: URL) -> Kind {
        Kind(rawValue: ps_kind(url.path)) ?? .other
    }
}

/// Changes when a file is written to, so copies of its contents go stale.
func fileStamp(_ url: URL) -> String {
    var info = stat()
    guard stat(url.path, &info) == 0 else { return "" }
    return "\(info.st_mtimespec.tv_sec).\(info.st_mtimespec.tv_nsec) \(info.st_size)"
}

/// What a folder's files are ordered by; the values match the core's.
enum SortOrder: Int {
    case name = 0, date = 1, size = 2
}

/// The folders and files beside `url`, in viewing order.
func openFolder(_ url: URL, sort: SortOrder, descending: Bool, mediaOnly: Bool)
    -> (files: [URL], index: Int)?
{
    guard
        let folder = ps_folder_open_sorted(
            url.path, Int32(sort.rawValue), descending ? 1 : 0, mediaOnly ? 1 : 0)
    else { return nil }
    defer { ps_folder_free(folder) }
    let files = (0..<ps_folder_count(folder)).map {
        URL(fileURLWithPath: String(cString: ps_folder_path(folder, $0)!))
    }
    return (files, Int(ps_folder_index(folder)))
}

struct Picture {
    var frames: [(image: CGImage, delay: TimeInterval)]
}

struct LoadError: Error {
    let message: String
}

/// Thread safe: the Rust loader does its own locking.
final class Loader: @unchecked Sendable {
    private let handle = ps_loader_new(0)!

    init() {
        ps_loader_set_fallback(handle, quickFallback)
    }

    func prefetch(_ urls: [URL]) {
        withPaths(urls) { ps_loader_prefetch(handle, $0, $1) }
    }

    /// Lets go of every picture kept.
    func rest() { ps_loader_rest(handle) }

    /// Screen-sized pictures to make ready, most urgent first.
    func readAhead(_ urls: [URL]) {
        withPaths(urls) { ps_loader_read_ahead(handle, $0, $1) }
    }

    private func withPaths(
        _ urls: [URL], _ body: (UnsafePointer<UnsafePointer<CChar>?>?, Int) -> Void
    ) {
        let strings = urls.map { strdup($0.path) }
        defer { strings.forEach { free($0) } }
        let pointers = strings.map { UnsafePointer($0) }
        pointers.withUnsafeBufferPointer { body($0.baseAddress, $0.count) }
    }

    /// Blocks; call from a background queue.
    func load(_ url: URL) -> Result<Picture, LoadError> {
        var status: Int32 = 0
        guard let image = ps_loader_load(handle, url.path, &status) else {
            if status == 1, let picture = systemLoad(url) {
                return .success(picture)
            }
            return .failure(LoadError(message: explain(url)))
        }
        return picture(from: image)
    }

    /// A picture ready to show this instant: full, or screen-sized. `complete`
    /// means there is nothing more to load.
    func quickReady(_ url: URL) -> (picture: Picture, complete: Bool)? {
        var complete: Int32 = 0
        guard let image = ps_loader_quick_ready(handle, url.path, &complete),
            case .success(let picture) = picture(from: image)
        else { return nil }
        return (picture, complete != 0)
    }

    /// As `quickReady`, but makes the picture if need be. Blocks.
    func quick(_ url: URL) -> (picture: Picture, complete: Bool)? {
        var status: Int32 = 0
        var complete: Int32 = 0
        guard let image = ps_loader_quick(handle, url.path, &status, &complete),
            case .success(let picture) = picture(from: image)
        else { return nil }
        return (picture, complete != 0)
    }

    /// A small picture for the strip. Blocks.
    func thumbnail(_ url: URL, size: Int) -> CGImage? {
        if Kind.of(url) == .video, let frame = videoFrame(url, size: size) { return frame }
        var status: Int32 = 0
        if let image = ps_loader_thumbnail(handle, url.path, UInt32(size), &status) {
            if case .success(let picture) = picture(from: image) {
                return picture.frames[0].image
            }
            return nil
        }
        return status == 1 ? systemLoad(url, maxSize: size)?.frames[0].image : nil
    }

    /// Saves a file in another format. Blocks; `progress` returns false to stop.
    func export(
        _ url: URL, _ id: String, _ folder: URL, progress: @escaping (Double) -> Bool
    ) -> Result<URL, LoadError> {
        making(progress) { ps_export(handle, url.path, id, folder.path, $0, $1, $2) }
    }

    /// A copy, kept in the cache, of a video or sound macOS cannot play. As
    /// `export`.
    func playable(_ url: URL, progress: @escaping (Double) -> Bool) -> Result<URL, LoadError> {
        making(progress) { ps_playable(url.path, $0, $1, $2) }
    }

    private typealias Step = @convention(c) (UnsafeMutableRawPointer?, UInt64, UInt64) -> Int32

    private func making(
        _ progress: @escaping (Double) -> Bool,
        _ work: (Step, UnsafeMutableRawPointer, UnsafeMutablePointer<Int32>)
            -> UnsafeMutablePointer<CChar>?
    ) -> Result<URL, LoadError> {
        final class Report {
            let call: (Double) -> Bool
            init(_ call: @escaping (Double) -> Bool) { self.call = call }
        }
        let report = Report(progress)
        var status: Int32 = 0
        let text = withExtendedLifetime(report) {
            work(
                { context, done, total in
                    let report = Unmanaged<Report>.fromOpaque(context!).takeUnretainedValue()
                    return report.call(Double(done) / Double(max(total, 1))) ? 1 : 0
                }, Unmanaged.passUnretained(report).toOpaque(), &status)
        }
        guard let text else { return .failure(LoadError(message: "Nothing was saved.")) }
        defer { ps_string_free(text) }
        let said = String(cString: text)
        return status == 0
            ? .success(URL(fileURLWithPath: said)) : .failure(LoadError(message: said))
    }

    /// How many exports are under way.
    var exporting: Int { ps_exporting(handle) }

    /// Stops them all, for the app to close.
    func stopExports() { ps_export_stop(handle) }

    private func picture(from image: OpaquePointer) -> Result<Picture, LoadError> {
        periscopePicture(image)
    }

    /// A frame near the start, of a video macOS can play. Blocks.
    private func videoFrame(_ url: URL, size: Int) -> CGImage? {
        let maker = AVAssetImageGenerator(asset: AVURLAsset(url: url))
        maker.appliesPreferredTrackTransform = true
        maker.maximumSize = CGSize(width: size, height: size)
        // The very beginning is often black. Any frame near will do.
        let start = CMTime(value: 1, timescale: 1)
        return (try? maker.copyCGImage(at: start, actualTime: nil))
            ?? (try? maker.copyCGImage(at: .zero, actualTime: nil))
    }

    /// ImageIO covers what the core does not: HEIC, AVIF, JPEG XL, PSD and more.
    private func systemLoad(_ url: URL, maxSize: Int = 16384) -> Picture? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxSize,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        return Picture(frames: [(image, 0)])
    }
}

/// Quick pictures of what only ImageIO reads, such as HEIC, for the core's
/// read-ahead. Runs on its threads.
private func quickFallback(_ path: UnsafePointer<CChar>?, _ max: UInt32) -> OpaquePointer? {
    autoreleasepool {
        let url = URL(fileURLWithPath: String(cString: path!)) as CFURL
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: Int(max),
        ]
        guard let source = CGImageSourceCreateWithURL(url, nil),
            let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary),
            let context = CGContext(
                data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                bytesPerRow: image.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        guard let pixels = context.data else { return nil }
        return ps_image_new(
            UInt32(image.width), UInt32(image.height), pixels.assumingMemoryBound(to: UInt8.self))
    }
}

/// Takes ownership of a picture from the core.
private func periscopePicture(_ image: OpaquePointer) -> Result<Picture, LoadError> {
    // Freed once the last CGImage made from it has gone.
    let owner = ImageOwner(image)
    let width = Int(ps_image_width(image))
    let height = Int(ps_image_height(image))
    let frames = (0..<ps_image_frame_count(image)).compactMap {
        index -> (image: CGImage, delay: TimeInterval)? in
        let retained = Unmanaged.passRetained(owner)
        guard
            let provider = CGDataProvider(
                dataInfo: retained.toOpaque(),
                data: ps_image_pixels(image, index)!,
                size: width * height * 4,
                releaseData: { info, _, _ in
                    Unmanaged<ImageOwner>.fromOpaque(info!).release()
                })
        else {
            retained.release()
            return nil
        }
        guard
            let cg = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
                bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        else { return nil }
        return (cg, TimeInterval(ps_image_delay_ms(image, index)) / 1000)
    }
    return frames.isEmpty
        ? .failure(LoadError(message: "This file is too large to show."))
        : .success(Picture(frames: frames))
}

/// The one picture of a drawn page or model, if it was made.
func cgImage(_ image: OpaquePointer?) -> CGImage? {
    guard let image, case .success(let picture) = periscopePicture(image) else { return nil }
    return picture.frames[0].image
}

private final class ImageOwner {
    let pointer: OpaquePointer
    init(_ pointer: OpaquePointer) { self.pointer = pointer }
    deinit { ps_image_free(pointer) }
}

/// Why a file that failed to load is not shown.
private func explain(_ url: URL) -> String {
    guard let text = ps_explain(url.path) else { return "This file could not be read." }
    defer { ps_string_free(text) }
    return String(cString: text)
}

/// Bytes to download before `Loader.playable` can work; nil if it never can.
func playableDownload() -> Int? {
    let size = ps_playable_download()
    return size < 0 ? nil : Int(size)
}

/// What the system knows of a file, for the details.
func systemInfo(_ url: URL) -> [(String, String)] {
    var rows: [(String, String)] = []
    let about = try? url.resourceValues(forKeys: [
        .localizedTypeDescriptionKey, .contentModificationDateKey,
    ])
    if let kind = about?.localizedTypeDescription { rows.append(("Kind", kind)) }
    if let changed = about?.contentModificationDate {
        rows.append(("Changed", changed.formatted(date: .abbreviated, time: .shortened)))
    }
    let folder = url.deletingLastPathComponent().path
    rows.append(("Folder", (folder as NSString).abbreviatingWithTildeInPath))
    return rows
}

/// File details as label and value pairs.
func fileInfo(_ url: URL) -> [(String, String)] {
    guard let text = ps_info(url.path) else { return [] }
    defer { ps_string_free(text) }
    return String(cString: text).split(separator: "\n").compactMap {
        let parts = $0.split(separator: "\t", maxSplits: 1)
        return parts.count == 2 ? (String(parts[0]), String(parts[1])) : nil
    }
}

/// The formats a file can be saved in, the likeliest first. Reads the file.
func exportTargets(_ url: URL) -> [ExportTarget] {
    guard let text = ps_export_targets(url.path) else { return [] }
    defer { ps_string_free(text) }
    return String(cString: text).split(separator: "\n").compactMap {
        let parts = $0.split(separator: "\t")
        guard parts.count == 3 else { return nil }
        return ExportTarget(
            id: String(parts[0]), name: String(parts[1]), download: Int(parts[2]) ?? 0)
    }
}

/// Whether folders opened from now on list hidden files.
func showHidden(_ show: Bool) { ps_show_hidden(show ? 1 : 0) }

/// Kinds of files and the extensions under each, for picking default apps.
func typeGroups() -> [(name: String, types: [String])] {
    guard let text = ps_type_groups() else { return [] }
    defer { ps_string_free(text) }
    return String(cString: text).split(separator: "\n").map {
        let parts = $0.split(separator: "\t").map(String.init)
        return (parts[0], Array(parts.dropFirst()))
    }
}
