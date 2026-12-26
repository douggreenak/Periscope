import AppKit
import CPeriscope

/// Offers newer releases and puts them in place of this copy.
final class Updater: NSObject, NSMenuItemValidation {
    private static let automaticKey = "autoUpdate"
    private static let checkedKey = "updateChecked"
    /// Automatic checks are at least this far apart.
    private static let betweenChecks: TimeInterval = 20 * 60 * 60

    private unowned let viewer: ViewerController
    private var busy = false

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }

    var automatic: Bool {
        get { UserDefaults.standard.object(forKey: Self.automaticKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: Self.automaticKey) }
    }

    init(viewer: ViewerController) {
        self.viewer = viewer
    }

    /// Set once the app is on its way out for a new copy.
    private(set) var restarting = false

    /// The daily check, a moment after start so it cannot slow the first picture.
    /// The app may then stay running for days, so it looks again each hour and
    /// whenever its window comes forward.
    func checkSoon() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [self] in checkIfDue() }
        Timer.scheduledTimer(withTimeInterval: 60 * 60, repeats: true) { [weak self] _ in
            self?.checkIfDue()
        }
        NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: viewer.window, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { self?.checkIfDue() }
        }
    }

    private var tried = Date.distantPast

    private func checkIfDue() {
        // Never unasked over a slideshow, full screen, a Quick Look or another question,
        // and not with no window to ask in.
        guard automatic, let window = viewer.window, window.isVisible,
            window.attachedSheet == nil, !window.styleMask.contains(.fullScreen),
            viewer.slideshow == nil, !viewer.peeking
        else { return }
        let now = Date()
        let last = UserDefaults.standard.double(forKey: Self.checkedKey)
        // Without a network nothing is recorded; do not ask again at every click.
        guard now.timeIntervalSince1970 - last >= Self.betweenChecks,
            now.timeIntervalSince(tried) >= 10 * 60
        else { return }
        tried = now
        check(asked: false)
    }

    @objc func checkForUpdates(_ sender: Any?) {
        check(asked: true)
    }

    @objc func toggleAutomatic(_ sender: Any?) {
        automatic.toggle()
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(toggleAutomatic(_:)) {
            item.state = automatic ? .on : .off
        }
        return true
    }

    /// `asked` is true when the user chose to, and so wants to hear the answer
    /// whatever it is.
    private func check(asked: Bool) {
        if busy { return }
        busy = true
        let current = version
        DispatchQueue.global(qos: .utility).async { [self] in
            var status: Int32 = 0
            let text = take(ps_update_check(current, 2, &status))
            DispatchQueue.main.async { [self] in
                busy = false
                if status != 2 {
                    UserDefaults.standard.set(
                        Date().timeIntervalSince1970, forKey: Self.checkedKey)
                }
                switch status {
                case 1: offer(text)
                case 0 where asked: tell("Periscope is up to date", "Version \(current) is the newest.")
                case 2 where asked: tell("Could not check for updates", text)
                default: break
                }
            }
        }
    }

    private func take(_ text: UnsafeMutablePointer<CChar>?) -> String {
        guard let text else { return "" }
        defer { ps_string_free(text) }
        return String(cString: text)
    }

    private func tell(_ title: String, _ message: String) {
        guard let window = viewer.window else { return }
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = message
        alert.beginSheetModal(for: window)
    }

    private func offer(_ update: String) {
        let fields = update.components(separatedBy: "\t")
        // One question at a time.
        guard fields.count == 4, let window = viewer.window, window.attachedSheet == nil
        else { return }
        let megabytes = (Int(fields[2]) ?? 0) / 1_000_000 + 1
        let alert = NSAlert()
        alert.messageText = "Periscope \(fields[0]) is available"
        alert.informativeText =
            "You have \(version). The download is \(megabytes) MB, and Periscope restarts when it is done."
        alert.addButton(withTitle: "Update")
        alert.addButton(withTitle: "Later")
        alert.beginSheetModal(for: window) { [self] answer in
            if answer == .alertFirstButtonReturn {
                // After this sheet has gone.
                DispatchQueue.main.async { self.run(update) }
            }
        }
    }

    /// Shared with the download's thread.
    private final class Progress {
        private let lock = NSLock()
        private var fraction = 0.0
        private var stopped = false

        func report(_ value: Double) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            fraction = value
            return !stopped
        }

        func stop() {
            lock.lock()
            stopped = true
            lock.unlock()
        }

        var state: (fraction: Double, stopped: Bool) {
            lock.lock()
            defer { lock.unlock() }
            return (fraction, stopped)
        }
    }

    /// Downloads, installs and restarts, showing how far it has got.
    private func run(_ update: String) {
        guard let window = viewer.window else { return }
        let bundle = Bundle.main.bundleURL
        let folder = bundle.deletingLastPathComponent()
        // macOS runs a quarantined app from a read-only copy, which cannot be replaced.
        guard bundle.pathExtension == "app", !bundle.path.contains("/AppTranslocation/"),
            FileManager.default.isWritableFile(atPath: folder.path)
        else {
            tell(
                "Cannot update this copy",
                "Move Periscope to the Applications folder, open it from there, and try again.")
            return
        }

        busy = true
        let progress = Progress()
        let bar = NSProgressIndicator(frame: NSRect(x: 0, y: 0, width: 260, height: 20))
        bar.isIndeterminate = false
        bar.maxValue = 1
        let alert = NSAlert()
        alert.messageText = "Updating Periscope"
        alert.informativeText = "Downloading…"
        alert.accessoryView = bar
        let cancel = alert.addButton(withTitle: "Cancel")
        alert.beginSheetModal(for: window) { _ in progress.stop() }
        let ticker = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { _ in
            bar.doubleValue = progress.state.fraction
        }

        let downloads = FileManager.default
            .urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Periscope/updates")
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            var status: Int32 = 0
            let context = Unmanaged.passUnretained(progress).toOpaque()
            let text = withExtendedLifetime(progress) {
                take(
                    ps_update_download(
                        update, downloads.path,
                        { context, done, total in
                            let progress = Unmanaged<Progress>.fromOpaque(context!)
                                .takeUnretainedValue()
                            return progress.report(Double(done) / Double(max(total, 1))) ? 1 : 0
                        }, context, &status))
            }
            DispatchQueue.main.async { [self] in
                ticker.invalidate()
                if progress.state.stopped {
                    busy = false
                    return
                }
                if status != 0 {
                    finish(alert, failure: text)
                    return
                }
                // Stopping half way would leave a broken copy.
                cancel.isEnabled = false
                alert.informativeText = "Installing…"
                bar.doubleValue = 1
                DispatchQueue.global(qos: .userInitiated).async { [self] in
                    let failure = install(URL(fileURLWithPath: text), over: bundle)
                    DispatchQueue.main.async { [self] in
                        if let failure {
                            finish(alert, failure: failure)
                        } else {
                            restart(bundle)
                        }
                    }
                }
            }
        }
    }

    private func finish(_ alert: NSAlert, failure: String) {
        busy = false
        viewer.window?.endSheet(alert.window)
        DispatchQueue.main.async { self.tell("The update failed", failure) }
    }

    /// Swaps the app in the disk image for this one. Returns why if it cannot.
    private func install(_ image: URL, over bundle: URL) -> String? {
        let files = FileManager.default
        let folder = bundle.deletingLastPathComponent()
        let mount = files.temporaryDirectory
            .appendingPathComponent("periscope-update-\(UUID().uuidString)")
        let staged = folder.appendingPathComponent(".Periscope-new.app")
        let old = folder.appendingPathComponent(".Periscope-old.app")
        defer {
            _ = tool("/usr/bin/hdiutil", ["detach", mount.path, "-force"])
            try? files.removeItem(at: staged)
        }
        guard
            tool(
                "/usr/bin/hdiutil",
                ["attach", image.path, "-nobrowse", "-readonly", "-mountpoint", mount.path])
        else { return "The downloaded disk image could not be opened." }
        try? files.removeItem(at: staged)
        try? files.removeItem(at: old)
        let new = mount.appendingPathComponent("Periscope.app")
        guard tool("/usr/bin/ditto", [new.path, staged.path]),
            tool("/usr/bin/codesign", ["--verify", "--deep", "--strict", staged.path]),
            Bundle(url: staged)?.bundleIdentifier == Bundle.main.bundleIdentifier
        else { return "The downloaded app did not pass its checks." }
        do {
            try files.moveItem(at: bundle, to: old)
            do {
                try files.moveItem(at: staged, to: bundle)
            } catch {
                try files.moveItem(at: old, to: bundle)
                throw error
            }
        } catch {
            return error.localizedDescription
        }
        try? files.removeItem(at: old)
        return nil
    }

    private func tool(_ path: String, _ arguments: [String]) -> Bool {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = arguments
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return false }
        process.waitUntilExit()
        return process.terminationStatus == 0
    }

    /// Opens the new copy once this one has gone, on the same file.
    private func restart(_ bundle: URL) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        var arguments = [
            "-c",
            #"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; if [ -n "$2" ]; then open -a "$1" "$2"; else open "$1"; fi"#,
            "sh", String(ProcessInfo.processInfo.processIdentifier), bundle.path,
        ]
        if let file = viewer.current { arguments.append(file.path) }
        process.arguments = arguments
        if (try? process.run()) == nil {
            tell("Updated", "Close and reopen Periscope to use the new version.")
            return
        }
        if let sheet = viewer.window?.attachedSheet { viewer.window?.endSheet(sheet) }
        restarting = true
        NSApp.terminate(nil)
    }
}
