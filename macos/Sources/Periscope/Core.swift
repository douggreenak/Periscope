import CPeriscope
import CoreGraphics
import Foundation
import ImageIO

enum Kind: Int32 {
    case other = 0, image = 1, video = 2

    static func of(_ url: URL) -> Kind {
        Kind(rawValue: ps_kind(url.path)) ?? .other
    }
}

/// The media files beside `url`, in viewing order.
func openFolder(_ url: URL) -> (files: [URL], index: Int)? {
    guard let folder = ps_folder_open(url.path) else { return nil }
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

    func prefetch(_ urls: [URL]) {
        let strings = urls.map { strdup($0.path) }
        defer { strings.forEach { free($0) } }
        var pointers = strings.map { UnsafePointer($0) }
        pointers.withUnsafeMutableBufferPointer {
            ps_loader_prefetch(handle, $0.baseAddress, $0.count)
        }
    }

    /// Blocks; call from a background queue.
    func load(_ url: URL) -> Result<Picture, LoadError> {
        var status: Int32 = 0
        guard let image = ps_loader_load(handle, url.path, &status) else {
            if status == 1, let picture = systemLoad(url) {
                return .success(picture)
            }
            return .failure(LoadError(message: "This file could not be read."))
        }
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

    /// ImageIO covers what the core does not: HEIC, AVIF, JPEG XL, PSD and more.
    private func systemLoad(_ url: URL) -> Picture? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: 16384,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        return Picture(frames: [(image, 0)])
    }
}

private final class ImageOwner {
    let pointer: OpaquePointer
    init(_ pointer: OpaquePointer) { self.pointer = pointer }
    deinit { ps_image_free(pointer) }
}
