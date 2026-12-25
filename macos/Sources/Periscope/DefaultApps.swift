import AppKit
import UniformTypeIdentifiers

/// Which app opens each type of file, and making it this one or giving it back.
enum DefaultApps {
    private static let key = "defaultsBefore"
    private static let ours = Bundle.main.bundleURL.standardizedFileURL

    /// The app a type opened in before it was given to Periscope.
    static func before(_ ext: String) -> URL? {
        let kept = UserDefaults.standard.dictionary(forKey: key) as? [String: String]
        guard let path = kept?[ext], FileManager.default.fileExists(atPath: path) else { return nil }
        return URL(fileURLWithPath: path)
    }

    static func current(_ ext: String) -> URL? {
        guard let type = UTType(filenameExtension: ext) else { return nil }
        return NSWorkspace.shared.urlForApplication(toOpen: type)
    }

    static func isOurs(_ app: URL?) -> Bool { app?.standardizedFileURL == ours }

    /// Gives types to Periscope, or back to what had them. One at a time, as
    /// macOS asks about each. Stops at the first that is refused, as nobody wants
    /// to say no twenty times. Returns the type it stopped at, and those that
    /// have no other app to go back to.
    @MainActor
    static func set(_ types: [String], toUs: Bool, progress: (Int) -> Void) async -> (
        refused: String?, stuck: [String]
    ) {
        var kept = UserDefaults.standard.dictionary(forKey: key) as? [String: String] ?? [:]
        var stuck: [String] = []
        defer { UserDefaults.standard.set(kept, forKey: key) }
        for (at, ext) in types.enumerated() {
            progress(at + 1)
            let now = current(ext)
            if isOurs(now) == toUs { continue }
            guard let type = UTType(filenameExtension: ext) else {
                stuck.append(ext)
                continue
            }
            let app: URL?
            if toUs {
                if let now { kept[ext] = now.path }
                app = ours
            } else {
                app =
                    before(ext)
                    ?? NSWorkspace.shared.urlsForApplications(toOpen: type).first { !isOurs($0) }
            }
            guard let app else {
                stuck.append(ext)
                continue
            }
            do {
                try await NSWorkspace.shared.setDefaultApplication(at: app, toOpen: type)
            } catch {
                return (ext, stuck)
            }
            // Word of a refusal does not always come as an error.
            if isOurs(current(ext)) != toUs { return (ext, stuck) }
        }
        return (nil, stuck)
    }
}

/// Full Disk Access, without which macOS asks about, or hides, many folders.
enum DiskAccess {
    /// macOS has no way to ask but to try something it guards.
    static var granted: Bool {
        let guarded = NSHomeDirectory() + "/Library/Application Support/com.apple.TCC/TCC.db"
        let file = Darwin.open(guarded, O_RDONLY)
        guard file >= 0 else { return false }
        Darwin.close(file)
        return true
    }

    static func openSettings() {
        // Trying first puts Periscope in the list there.
        _ = granted
        let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
        NSWorkspace.shared.open(URL(string: page)!)
    }

    /// Asks once, the first time there is a window to ask in.
    static func askOnce(in window: NSWindow) {
        let key = "askedDiskAccess"
        guard !UserDefaults.standard.bool(forKey: key), window.attachedSheet == nil, window.isVisible
        else { return }
        UserDefaults.standard.set(true, forKey: key)
        if granted { return }
        let alert = NSAlert()
        alert.messageText = "Let Periscope open every folder?"
        alert.informativeText =
            "Without Full Disk Access, macOS asks again for the Desktop, Documents, Downloads and each drive, and hides some folders altogether.\n\nIn System Settings, turn on Periscope in the list. macOS then reopens Periscope. This can be changed at any time."
        alert.addButton(withTitle: "Open System Settings")
        alert.addButton(withTitle: "Not Now")
        alert.beginSheetModal(for: window) { answer in
            if answer == .alertFirstButtonReturn { openSettings() }
        }
    }
}
