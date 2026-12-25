import AppKit
import ApplicationServices
import ServiceManagement

/// Space in Finder opens Periscope in place of Quick Look.
///
/// macOS has no setting for this, so Periscope stays open without a window,
/// watches for Space while Finder is in front, and keeps that one key press
/// from Finder. Every other key is passed on without a look at what it is.
final class QuickLook: NSObject, NSMenuDelegate {
    private static let key = "replaceQuickLook"
    private static let finder = "com.apple.finder"

    var onPeek: ((URL) -> Void)?
    var onChange: (() -> Void)?
    var openSettings: (() -> Void)?
    var quit: (() -> Void)?
    private var watcher: KeyWatcher?
    private var waiting: Timer?
    private var status: NSStatusItem?

    var isOn: Bool { UserDefaults.standard.bool(forKey: Self.key) }
    /// On, and allowed to be.
    var isWorking: Bool { watcher != nil }

    /// Takes up where the last run left off.
    func start() {
        if isOn { begin(asking: false) }
    }

    func set(_ on: Bool) {
        guard on != isOn else { return }
        UserDefaults.standard.set(on, forKey: Self.key)
        if on {
            begin(asking: true)
        } else {
            end()
        }
        // So that it also works after the next login. Not vital, so quiet.
        if on {
            try? SMAppService.mainApp.register()
        } else {
            try? SMAppService.mainApp.unregister()
        }
        onChange?()
    }

    private func begin(asking: Bool) {
        showStatus()
        let option = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        if AXIsProcessTrustedWithOptions([option: asking] as CFDictionary) { watch() }
        // Notices being allowed, and also being allowed no longer.
        waiting?.invalidate()
        waiting = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            guard let self else { return }
            let allowed = AXIsProcessTrusted()
            if allowed && self.watcher == nil {
                self.watch()
            } else if !allowed && self.watcher != nil {
                self.watcher?.stop()
                self.watcher = nil
                self.onChange?()
            }
        }
        waiting?.tolerance = 1
        if asking {
            // Asks now rather than at the first press of Space.
            DispatchQueue.global().async { _ = FinderSelection.mayAsk(prompt: true) }
        }
    }

    private func watch() {
        watcher = KeyWatcher { [weak self] in self?.pressed() }
        onChange?()
    }

    private func end() {
        waiting?.invalidate()
        waiting = nil
        watcher?.stop()
        watcher = nil
        if let status { NSStatusBar.system.removeStatusItem(status) }
        status = nil
    }

    private func pressed() {
        DispatchQueue.global(qos: .userInteractive).async { [weak self] in
            guard let url = FinderSelection.first() else { return }
            DispatchQueue.main.async { self?.onPeek?(url) }
        }
    }

    /// Gives the keyboard back to Finder.
    static func returnToFinder() {
        NSRunningApplication.runningApplications(withBundleIdentifier: finder).first?.activate()
    }

    static func openAccessibility() {
        let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        NSWorkspace.shared.open(URL(string: page)!)
    }

    // MARK: The menu bar, where it shows that Periscope is still there

    private func showStatus() {
        guard status == nil else { return }
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = NSImage(
            systemSymbolName: "eye", accessibilityDescription: "Periscope Quick Look")
        item.button?.toolTip = "Periscope replaces Quick Look"
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        status = item
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        func add(_ title: String, _ action: Selector) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            menu.addItem(item)
            return item
        }
        add("Replace Quick Look", #selector(turnOff(_:))).state = .on
        if !isWorking {
            _ = add("Allow in System Settings…", #selector(allow(_:)))
        }
        menu.addItem(.separator())
        _ = add("Settings…", #selector(settings(_:)))
        _ = add("Quit Periscope", #selector(leave(_:)))
    }

    @objc private func turnOff(_ sender: Any?) { set(false) }
    @objc private func allow(_ sender: Any?) { Self.openAccessibility() }
    @objc private func settings(_ sender: Any?) { openSettings?() }
    @objc private func leave(_ sender: Any?) { quit?() }

    // MARK: The file highlighted in Finder

    private enum FinderSelection {
        private static let target = NSAppleEventDescriptor(bundleIdentifier: QuickLook.finder)

        static func mayAsk(prompt: Bool) -> Bool {
            guard let address = target.aeDesc else { return false }
            return AEDeterminePermissionToAutomateTarget(
                address, typeWildCard, typeWildCard, prompt) == noErr
        }

        /// `get selection as alias list`. Blocks for up to two seconds.
        static func first() -> URL? {
            let selection = NSAppleEventDescriptor.record()
            selection.setDescriptor(.init(typeCode: typeProperty), forKeyword: AEKeyword(keyAEDesiredClass))
            selection.setDescriptor(.null(), forKeyword: AEKeyword(keyAEContainer))
            selection.setDescriptor(.init(enumCode: OSType(formPropertyID)), forKeyword: AEKeyword(keyAEKeyForm))
            selection.setDescriptor(.init(typeCode: 0x7365_6C65), forKeyword: AEKeyword(keyAEKeyData))  // sele
            guard let object = selection.coerce(toDescriptorType: typeObjectSpecifier) else { return nil }
            let event = NSAppleEventDescriptor(
                eventClass: AEEventClass(kAECoreSuite), eventID: AEEventID(kAEGetData),
                targetDescriptor: target, returnID: AEReturnID(kAutoGenerateReturnID),
                transactionID: AETransactionID(kAnyTransactionID))
            event.setParam(object, forKeyword: keyDirectObject)
            event.setParam(.init(typeCode: 0x616C_7374), forKeyword: AEKeyword(keyAERequestedType))  // alst
            guard let reply = try? event.sendEvent(options: [.waitForReply, .neverInteract], timeout: 2),
                let list = reply.paramDescriptor(forKeyword: keyDirectObject)
            else { return nil }
            let first = list.numberOfItems > 0 ? list.atIndex(1) : list
            guard let data = first?.coerce(toDescriptorType: typeFileURL)?.data,
                let url = URL(dataRepresentation: data, relativeTo: nil)
            else { return nil }
            return url.standardizedFileURL
        }
    }
}

/// Sees keys before other apps do, on a thread of its own so that nothing
/// Periscope is busy with can hold up typing.
private final class KeyWatcher {
    private let onSpace: () -> Void
    private var tap: CFMachPort?
    private var loop: CFRunLoop?
    private let lock = NSLock()
    private var stopped = false
    /// When a key other than Space last went down, which may be the start of a
    /// name typed to find a file.
    private var typed: CFAbsoluteTime = 0

    init(onSpace: @escaping () -> Void) {
        self.onSpace = onSpace
        let thread = Thread { [self] in run() }
        thread.name = "Quick Look keys"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    func stop() {
        lock.lock()
        defer { lock.unlock() }
        stopped = true
        if let tap { CGEvent.tapEnable(tap: tap, enable: false) }
        if let loop { CFRunLoopStop(loop) }
    }

    private func run() {
        let created = CGEvent.tapCreate(
            tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
            eventsOfInterest: CGEventMask(1 << CGEventType.keyDown.rawValue),
            callback: { _, type, event, context in
                let watcher = Unmanaged<KeyWatcher>.fromOpaque(context!).takeUnretainedValue()
                return watcher.handle(type, event) ? nil : Unmanaged.passUnretained(event)
            }, userInfo: Unmanaged.passUnretained(self).toOpaque())
        guard let created else { return }
        let source = CFMachPortCreateRunLoopSource(nil, created, 0)
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, .commonModes)
        lock.lock()
        tap = created
        loop = CFRunLoopGetCurrent()
        let already = stopped
        lock.unlock()
        // The thread holds on to `self` for as long as keys may arrive.
        if !already { CFRunLoopRun() }
        CFMachPortInvalidate(created)
    }

    /// Returns whether the key goes no further.
    private func handle(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            lock.lock()
            if let tap, !stopped { CGEvent.tapEnable(tap: tap, enable: true) }
            lock.unlock()
            return false
        }
        guard type == .keyDown else { return false }
        let now = CFAbsoluteTimeGetCurrent()
        let space = event.getIntegerValueField(.keyboardEventKeycode) == 49
        guard space else {
            // Arrows and other keys without a letter are not typing.
            let code = event.getIntegerValueField(.keyboardEventKeycode)
            let plain = event.flags.intersection([.maskCommand, .maskControl]).isEmpty
            typed = plain && code < 48 && code != 36 ? now : 0
            return false
        }
        let held: CGEventFlags = [.maskCommand, .maskControl, .maskAlternate, .maskShift]
        guard event.flags.intersection(held).isEmpty,
            event.getIntegerValueField(.keyboardEventAutorepeat) == 0,
            now - typed > 1, finderWaits()
        else { return false }
        onSpace()
        return true
    }

    /// Finder has the keyboard, and is not taking in text or showing a menu.
    private func finderWaits() -> Bool {
        let system = AXUIElementCreateSystemWide()
        // Finder may be busy; better its own Quick Look than a stuck keyboard.
        AXUIElementSetMessagingTimeout(system, 0.25)
        var value: CFTypeRef?
        let got =
            AXUIElementCopyAttributeValue(system, kAXFocusedUIElementAttribute as CFString, &value)
        guard got == .success, let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
            return false
        }
        let element = value as! AXUIElement
        var pid: pid_t = 0
        guard AXUIElementGetPid(element, &pid) == .success,
            NSRunningApplication(processIdentifier: pid)?.bundleIdentifier == "com.apple.finder"
        else { return false }
        AXUIElementSetMessagingTimeout(element, 0.25)
        var role: CFTypeRef?
        AXUIElementCopyAttributeValue(element, kAXRoleAttribute as CFString, &role)
        let busy = [
            "AXTextField", "AXTextArea", "AXComboBox", "AXMenu", "AXMenuItem", "AXMenuBarItem",
            "AXButton", "AXPopUpButton", "AXCheckBox", "AXRadioButton", "AXSlider",
        ]
        guard let role = role as? String else { return false }
        return !busy.contains(role)
    }
}
