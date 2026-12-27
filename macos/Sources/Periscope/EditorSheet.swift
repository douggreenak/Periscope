import AppKit
import CPeriscope

/// Editing, in a sheet of its own. Nothing is written until Save.
@MainActor
final class EditorSheet: NSObject, NSTextViewDelegate, NSTextFieldDelegate {
    private let handle: OpaquePointer
    private let url: URL
    private let parent: NSWindow
    private let saved: () -> Void
    private let closed: () -> Void
    private let panel: NSPanel
    private let kind: UInt32
    private var scroll: NSScrollView?
    private var text: NSTextView?
    /// Why each paragraph cannot be changed, by line.
    private var locks: [Int: String] = [:]
    private var grid: TableFileView?
    private let name = NSTextField(labelWithString: "")
    private let entry = NSTextField()
    private let status = NSTextField(wrappingLabelWithString: "")
    /// The cell in the entry, and what it was given.
    private var held: (sheet: String, row: Int, column: Int, given: String)?

    private static let room = (rows: 100, columns: 8)
    private static let lineBreak = "\u{2028}"

    init(
        _ handle: OpaquePointer, url: URL, over parent: NSWindow,
        saved: @escaping () -> Void, closed: @escaping () -> Void
    ) {
        self.handle = handle
        self.url = url
        self.parent = parent
        self.saved = saved
        self.closed = closed
        kind = ps_edit_kind(handle)
        let size = NSSize(
            width: max(640, min(parent.frame.width - 60, 1100)),
            height: max(440, min(parent.frame.height - 60, 800)))
        panel = NSPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        super.init()
        build(size)
    }

    deinit { ps_edit_free(handle) }

    private func build(_ size: NSSize) {
        let content = NSView(frame: NSRect(origin: .zero, size: size))
        let title = NSTextField(labelWithString: "Editing \(url.lastPathComponent)")
        title.font = .boldSystemFont(ofSize: 14)
        title.lineBreakMode = .byTruncatingMiddle
        let note = taken(ps_edit_note(handle))
        let about = NSTextField(
            wrappingLabelWithString: "Nothing is changed until you press Save. \(note)")
        about.textColor = .secondaryLabelColor
        about.font = .systemFont(ofSize: 11)
        let save = NSButton(title: "Save", target: self, action: #selector(save(_:)))
        save.keyEquivalent = "s"
        save.keyEquivalentModifierMask = .command
        save.bezelColor = .controlAccentColor
        let close = NSButton(title: "Close", target: self, action: #selector(close(_:)))
        close.keyEquivalent = "w"
        close.keyEquivalentModifierMask = .command

        var top = size.height
        title.frame = NSRect(x: 16, y: top - 30, width: size.width - 220, height: 20)
        title.autoresizingMask = [.width, .minYMargin]
        save.frame = NSRect(x: size.width - 96, y: top - 36, width: 84, height: 30)
        close.frame = NSRect(x: size.width - 182, y: top - 36, width: 84, height: 30)
        save.autoresizingMask = [.minXMargin, .minYMargin]
        close.autoresizingMask = [.minXMargin, .minYMargin]
        about.frame = NSRect(x: 16, y: top - 66, width: size.width - 32, height: 30)
        about.autoresizingMask = [.width, .minYMargin]
        top -= 70
        status.textColor = .systemOrange
        status.frame = NSRect(x: 16, y: 6, width: size.width - 32, height: 32)
        status.autoresizingMask = [.width, .maxYMargin]
        for view in [title, save, close, about, status] as [NSView] { content.addSubview(view) }
        let below: CGFloat = 40

        if kind == 1 {
            name.font = .boldSystemFont(ofSize: 12)
            name.frame = NSRect(x: 16, y: top - 24, width: 80, height: 18)
            name.autoresizingMask = [.minYMargin]
            entry.frame = NSRect(x: 100, y: top - 27, width: size.width - 116, height: 24)
            entry.autoresizingMask = [.width, .minYMargin]
            entry.placeholderString = "Pick a cell, type, and press Return"
            entry.delegate = self
            entry.usesSingleLineMode = true
            entry.cell?.isScrollable = true
            top -= 34
            let grid = TableFileView()
            grid.frame = NSRect(x: 0, y: below, width: size.width, height: top - below)
            grid.autoresizingMask = [.width, .height]
            grid.cells.room = Self.room
            grid.cells.onPick = { [weak self] in self?.picked() }
            grid.cells.onKey = { [weak self] in self?.key($0) ?? false }
            grid.show(TableFile(url))
            self.grid = grid
            for view in [name, entry, grid] as [NSView] { content.addSubview(view) }
        } else {
            let scroll = NSTextView.scrollableTextView()
            scroll.frame = NSRect(x: 0, y: below, width: size.width, height: top - below)
            scroll.autoresizingMask = [.width, .height]
            if let view = scroll.documentView as? NSTextView {
                fill(view)
                text = view
            }
            self.scroll = scroll
            content.addSubview(scroll)
        }
        panel.contentView = content
        panel.minSize = NSSize(width: 520, height: 360)
    }

    /// Puts the words in the box, with headings set large and what cannot be
    /// changed greyed.
    private func fill(_ view: NSTextView) {
        view.isRichText = false
        view.allowsUndo = true
        view.textContainerInset = NSSize(width: 12, height: 10)
        // Nothing may be altered that was not typed.
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.isAutomaticDataDetectionEnabled = false
        view.smartInsertDeleteEnabled = false
        let plain: NSFont =
            kind == 0
            ? .monospacedSystemFont(ofSize: 12, weight: .regular) : .systemFont(ofSize: 14)
        let spacing = NSMutableParagraphStyle()
        spacing.paragraphSpacing = kind == 0 ? 0 : 8
        let base: [NSAttributedString.Key: Any] = [
            .font: plain, .foregroundColor: NSColor.textColor, .paragraphStyle: spacing,
        ]
        let words = taken(ps_edit_text(handle))
        view.textStorage?.setAttributedString(NSAttributedString(string: words, attributes: base))
        view.typingAttributes = base
        if kind == 2 {
            var at = 0
            let sizes: [CGFloat] = [24, 20, 17, 15, 14, 14]
            for (line, paragraph) in words.components(separatedBy: "\n").enumerated() {
                let range = NSRange(location: at, length: (paragraph as NSString).length)
                at += range.length + 1
                let level = Int(ps_edit_heading(handle, line))
                if level > 0 {
                    view.textStorage?.addAttribute(
                        .font, value: NSFont.boldSystemFont(ofSize: sizes[min(level, 6) - 1]),
                        range: range)
                }
                if let why = ps_edit_locked(handle, line) {
                    locks[line] = taken(why)
                    view.textStorage?.addAttribute(
                        .foregroundColor, value: NSColor.secondaryLabelColor, range: range)
                }
            }
        }
        view.delegate = self
        view.setSelectedRange(NSRange(location: 0, length: 0))
    }

    func begin() {
        parent.beginSheet(panel)
        if let grid {
            panel.makeFirstResponder(grid.cells)
            grid.cells.pick(row: 0, column: 0)
        } else {
            panel.makeFirstResponder(text)
        }
    }

    private func say(_ what: String) { status.stringValue = what }

    // MARK: A line to a paragraph

    func textView(
        _ view: NSTextView, shouldChangeTextIn range: NSRange, replacementString new: String?
    ) -> Bool {
        guard kind == 2, let new else { return true }
        let whole = view.string as NSString
        let line = whole.substring(to: range.location).components(separatedBy: "\n").count - 1
        if let why = locks[line] {
            say(why)
            return false
        }
        if new.contains(where: { $0 == "\n" || $0 == "\r\n" || $0 == "\r" || $0 == "\u{2029}" }) {
            say("Paragraphs cannot be added here. Shift+Return starts a new line.")
            return false
        }
        if whole.substring(with: range).contains("\n") {
            say("Paragraphs cannot be joined or removed here.")
            return false
        }
        say("")
        return true
    }

    func textView(_ view: NSTextView, doCommandBy command: Selector) -> Bool {
        let breaks = [
            #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertLineBreak(_:)),
            #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)),
        ]
        guard kind == 2, breaks.contains(command),
            NSApp.currentEvent?.modifierFlags.contains(.shift) == true
        else { return false }
        view.insertText(Self.lineBreak, replacementRange: view.selectedRange())
        return true
    }

    // MARK: Cells

    /// Puts what was typed into the cell it was typed for. False, with the
    /// reason shown, if it cannot go there.
    @discardableResult
    private func commit() -> Bool {
        guard let grid, let now = held, entry.stringValue != now.given else { return true }
        var ok = false
        let typed = entry.stringValue
        var answer = taken(
            ps_edit_set_cell(handle, now.sheet, now.row, now.column, typed, &ok))
        guard ok else {
            say(answer)
            return false
        }
        let number = answer.first == "\u{1}"
        if number { answer.removeFirst() }
        // Only the sheet in sight can be drawn on.
        if grid.cells.picked?.sheet == now.sheet {
            grid.cells.setValue(now.row, now.column, answer, number: number)
        }
        held?.given = typed
        say("")
        return true
    }

    /// Another cell is picked: the last one's words go in, and its are shown.
    private func picked() {
        guard let grid else { return }
        let now = grid.cells.picked
        if let now, let held, now == (held.sheet, held.row, held.column) { return }
        let kept = commit()
        held = nil
        guard let now else {
            name.stringValue = ""
            entry.stringValue = ""
            entry.isEnabled = false
            return
        }
        var letters = ""
        var n = now.column
        repeat {
            letters = String(UnicodeScalar(UInt8(65 + n % 26))) + letters
            n = n / 26 - 1
        } while n >= 0
        name.stringValue = "\(letters)\(now.row + 1)"
        var ok = false
        let answer = taken(ps_edit_cell(handle, now.sheet, now.row, now.column, &ok))
        entry.isEnabled = ok
        entry.stringValue = ok ? answer : ""
        if ok {
            held = (now.sheet, now.row, now.column, answer)
            // What was wrong with the last cell is still worth reading.
            if kept { say("") }
        } else {
            say(answer)
        }
    }

    private func type(into words: String) {
        panel.makeFirstResponder(entry)
        entry.stringValue = words
        entry.currentEditor()?.selectedRange = NSRange(
            location: (words as NSString).length, length: 0)
    }

    private func key(_ event: NSEvent) -> Bool {
        guard let cells = grid?.cells else { return false }
        if !event.modifierFlags.intersection([.command, .control]).isEmpty { return false }
        let stretch = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 126: cells.move(rows: -1, columns: 0, stretch: stretch)
        case 125: cells.move(rows: 1, columns: 0, stretch: stretch)
        case 123: cells.move(rows: 0, columns: -1, stretch: stretch)
        case 124: cells.move(rows: 0, columns: 1, stretch: stretch)
        case 48: cells.move(rows: 0, columns: stretch ? -1 : 1, stretch: false)
        case 36, 76, 120: if entry.isEnabled { type(into: entry.stringValue) }
        case 51, 117:
            if entry.isEnabled {
                entry.stringValue = ""
                commit()
            }
        case 53: break
        default:
            // Typing over a cell, as in any spreadsheet.
            guard entry.isEnabled, let typed = event.characters,
                let first = typed.unicodeScalars.first, first.value >= 32,
                !(0xF700...0xF8FF).contains(first.value)
            else { return false }
            type(into: typed)
        }
        return true
    }

    func control(
        _ control: NSControl, textView: NSTextView, doCommandBy command: Selector
    ) -> Bool {
        if command == #selector(NSResponder.insertNewline(_:)) {
            if commit(), let cells = grid?.cells {
                panel.makeFirstResponder(cells)
                cells.move(rows: 1, columns: 0, stretch: false)
            }
            return true
        }
        if command == #selector(NSResponder.cancelOperation(_:)) {
            entry.stringValue = held?.given ?? ""
            panel.makeFirstResponder(grid?.cells)
            return true
        }
        return false
    }

    // MARK: Saving and leaving

    /// Gives the editor what is in the sheet; why not, if it cannot take it.
    private func gather() -> String? {
        if grid != nil { return commit() ? nil : status.stringValue }
        guard let text, let why = ps_edit_set_text(handle, text.string) else { return nil }
        return taken(why)
    }

    private var unsaved: Bool { gather() != nil || ps_edit_dirty(handle) }

    @discardableResult
    private func write() -> Bool {
        if let why = gather() {
            say(why)
            return false
        }
        guard ps_edit_dirty(handle) else {
            say("There is nothing new to save.")
            return true
        }
        if let why = ps_edit_save(handle) {
            let alert = NSAlert()
            alert.messageText = "Not Saved"
            alert.informativeText = taken(why)
            alert.beginSheetModal(for: panel)
            return false
        }
        if let grid {
            // Read again, so that what shows is what was written.
            let at = grid.cells.picked
            if let table = TableFile(url) {
                let sheet = (0..<table.sheets).first { table.name($0) == at?.sheet }
                held = nil
                grid.show(table, at: sheet ?? 0)
                if let at { grid.cells.pick(row: at.row, column: at.column) }
            }
        }
        saved()
        say("Saved. The file as it was is kept in Periscope's backups.")
        return true
    }

    @objc private func save(_ sender: Any?) { write() }

    private var question: NSAlert {
        let alert = NSAlert()
        alert.messageText = "Save Changes?"
        alert.informativeText = "Your changes are lost if they are not saved."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Keep Editing")
        alert.addButton(withTitle: "Discard").hasDestructiveAction = true
        return alert
    }

    private func end() {
        parent.endSheet(panel)
        panel.orderOut(nil)
        closed()
    }

    @objc private func close(_ sender: Any?) {
        guard unsaved else { return end() }
        question.beginSheetModal(for: panel) { [self] answer in
            if answer == .alertThirdButtonReturn || (answer == .alertFirstButtonReturn && write()) {
                end()
            }
        }
    }

    /// Before quitting: false to stay.
    func mayClose() -> Bool {
        guard unsaved else { return true }
        let answer = question.runModal()
        return answer == .alertThirdButtonReturn || (answer == .alertFirstButtonReturn && write())
    }
}
