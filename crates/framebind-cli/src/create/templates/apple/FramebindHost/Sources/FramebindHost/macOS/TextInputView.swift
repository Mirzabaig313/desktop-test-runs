#if os(macOS)
import AppKit
import FramebindHostFFI

/// The text input connection on a native Mac: the host view itself adopts `NSTextInputClient`, so
/// typing, an input method's marked text and its candidate window, and the press-and-hold accents
/// reach the field the app has focused. The host view stays the window's first responder (an
/// `NSTextInputContext` serves the first responder only), and the key route needs no second view.
///
/// It holds no text and no state of the field: every query reads Rust
/// (`framebind_host_editor_info`, `framebind_host_ime_text`, `framebind_host_ime_rect`,
/// `framebind_host_ime_offset_at`) and every edit goes to Rust (`framebind_host_ime_edit`,
/// and `framebind_host_ime_replace` for a text). Offsets
/// are UTF-16 units, as `NSRange`'s are. The `[UInt16]` this file makes for an edit is zeroed with
/// `memset_s` right after the call; the `String`, `NSString` and `NSAttributedString` AppKit hands in,
/// and the input method's own copy of what is typed, are out of reach. A secret
/// field's text is never here: its queries answer bullets, its row with no x and no width, and its
/// selection's end (D-SEC-20).
///
/// While a field has the focus (`textInputHeld`, set by the request drain), a key Rust passes on
/// goes to `interpretKeyEvents`, which types it through `insertText`, composes through
/// `setMarkedText`, or names a command (`doCommand(by:)`); Command-V passed on is the paste action.
/// Rust answered the key already, so nothing here sends it to `framebind_host_key` again.
extension HostView: NSTextInputClient {
    // MARK: the key route

    /// Hands a key Rust passed on to the text system, true when it went there. Only while a field
    /// has the focus. Command keys go on to AppKit, except Command-V, which is the paste action:
    /// the pasteboard is read inside this key event. The menu bar's Paste takes Command-V before
    /// `keyDown`, so one comes here only in an app whose menu has no such item.
    func passToTextInput(_ event: NSEvent) -> Bool {
        guard textInputHeld else { return false }
        let modifiers = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if modifiers.contains(.command) {
            guard modifiers.subtracting(.capsLock) == .command,
                KeyPress.character(of: event)?.properties.lowercaseMapping == "v"
            else { return false }
            paste(nil)
            return true
        }
        // One key can bring several calls (a committed syllable, then the next one's marked text).
        // When the first makes the app move the focus, the rest is dropped, by the input method too.
        keyLeftItsField = false
        isInterpretingKey = true
        interpretKeyEvents([event])
        isInterpretingKey = false
        if keyLeftItsField { discardInputMethodText() }
        keyLeftItsField = false
        return true
    }

    /// The paste action: the menu's Paste, Command-V passed on, and whatever else sends `paste:`
    /// (an accessibility client). It is a user's act by itself, whatever AppKit's current event is:
    /// Rust has no way to call it. It sends `MENU PASTE` when Rust says that Paste does something
    /// (`perform`); the request drain that follows within this call reads the pasteboard.
    @objc func paste(_ sender: Any?) {
        pasteActionRuns = true
        defer { pasteActionRuns = false }
        systemCall { perform(.paste) }
    }

    // MARK: running calls

    /// Runs `body` as one of the text system's calls into this view: the requests it causes are not
    /// told back to the input method, which made the change.
    func systemCall(_ body: () -> Void) {
        systemCalls += 1
        defer { systemCalls -= 1 }
        body()
    }

    var isInSystemCall: Bool { systemCalls > 0 }

    /// One edit with no text, then the after-call step.
    private func send(op: Int32, a: Int64 = 0, b: Int64 = 0) {
        let wanted = session?.imeEdit(op: op, units: [], a: a, b: b) ?? false
        afterCall?(wanted)
    }

    /// One text, its array zeroed once the call returns, in place of `replacement` when AppKit gave
    /// one (an accent chosen from the press-and-hold menu replaces the letter before the caret), else
    /// of the composition or the selection; then `selecting` inside a marked text. One call into
    /// Rust, which stops when the app moves the focus in the middle. True when a frame is wanted.
    private func sendText(op: Int32, _ text: String, replacing replacement: NSRange, selecting: NSRange? = nil)
        -> Bool
    {
        var units = Array(text.utf16)
        let range = Self.ends(Self.checked(replacement))
        let part = Self.ends(selecting)
        let wanted =
            session?.imeReplace(
                op: op, units: units, start: range.start, end: range.end, selectStart: part.start,
                selectEnd: part.end) ?? false
        units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) }
        return wanted
    }

    /// The two ends of a checked range, -1 and -1 for none.
    private static func ends(_ range: NSRange?) -> (start: Int, end: Int) {
        guard let range else { return (-1, -1) }
        return (range.location, range.location + range.length)
    }

    /// A range AppKit gave, nil for `NSNotFound` and for one whose end does not fit.
    private static func checked(_ range: NSRange) -> NSRange? {
        guard range.location != NSNotFound, range.location >= 0, range.length >= 0 else { return nil }
        let (_, overflow) = range.location.addingReportingOverflow(range.length)
        return overflow ? nil : range
    }

    /// The text AppKit hands in: an `NSString` or an `NSAttributedString`.
    private static func plainText(_ string: Any) -> String? {
        if let attributed = string as? NSAttributedString { return attributed.string }
        return string as? String
    }

    // MARK: NSTextInputClient: edits

    /// A newline in a one-line field is the Return key's action; any other text is committed.
    func insertText(_ string: Any, replacementRange: NSRange) {
        systemCall {
            inputMethodComposing = false
            guard !keyLeftItsField, let text = Self.plainText(string), let info = session?.editorInfo() else { return }
            if text == "\n", !info.has(Int32(FRAMEBIND_EDITOR_MULTILINE)) {
                send(op: Int32(FRAMEBIND_EDIT_ACTION), a: Int64(info.returnKey))
                return
            }
            let wanted = sendText(op: Int32(FRAMEBIND_EDIT_COMMIT), text, replacing: replacementRange)
            afterCall?(wanted)
        }
    }

    /// The marked text becomes the composing text with the caret after it. A selection inside the
    /// marked text (an input method's cursor in the middle of its candidate) goes with it.
    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        systemCall {
            let text = Self.plainText(string) ?? ""
            let marked = text.utf16.count
            inputMethodComposing = marked > 0
            guard !keyLeftItsField else { return }
            let part = Self.isInside(selectedRange, of: marked) ? selectedRange : nil
            let wanted = sendText(
                op: Int32(FRAMEBIND_EDIT_COMPOSE), text, replacing: replacementRange, selecting: part)
            afterCall?(wanted)
        }
    }

    /// Whether `range` lies in a marked text of `marked` units and does not end at its end.
    private static func isInside(_ range: NSRange, of marked: Int) -> Bool {
        guard let range = checked(range) else { return false }
        return range.location + range.length <= marked && !(range.location == marked && range.length == 0)
    }

    func unmarkText() {
        systemCall {
            inputMethodComposing = false
            send(op: Int32(FRAMEBIND_EDIT_FINISH_COMPOSING))
        }
    }

    /// A command the text system named for a key Rust passed on. Return in a one-line field is its
    /// action and Backspace the app's soft Backspace, as on the iPhone; every other command goes
    /// up the responder chain, which beeps when nothing takes it (Escape in a field).
    override func doCommand(by selector: Selector) {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)):
            insertText("\n", replacementRange: NSRange(location: NSNotFound, length: 0))
        case #selector(NSResponder.deleteBackward(_:)):
            systemCall {
                guard !keyLeftItsField else { return }
                let sample = KeySample(
                    key: Int32(FRAMEBIND_KEY_BACKSPACE), character: 0, modifiers: 0, isRepeat: false, soft: true)
                afterCall?(session?.key(sample).frame ?? false)
            }
        default:
            super.doCommand(by: selector)
        }
    }

    // MARK: NSTextInputClient: queries

    func selectedRange() -> NSRange {
        guard let info = session?.editorInfo() else { return NSRange(location: NSNotFound, length: 0) }
        return NSRange(location: info.selectionStart, length: info.selectionEnd - info.selectionStart)
    }

    func markedRange() -> NSRange {
        guard let composing = session?.editorInfo()?.composing else {
            return NSRange(location: NSNotFound, length: 0)
        }
        return NSRange(location: composing.start, length: composing.end - composing.start)
    }

    func hasMarkedText() -> Bool { session?.editorInfo()?.composing != nil }

    /// Not used: the framework underlines composing text itself.
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    /// The field's text of `range` (bullets for a secret), held to the text, at most
    /// `FRAMEBIND_MAX_IME_QUERY_UNITS` units; `actualRange` says which units came (one earlier
    /// when the range starts inside a surrogate pair). Nil without a focused field.
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let range = Self.checked(range), let length = session?.editorInfo()?.length else { return nil }
        let start = min(range.location, length)
        let end = min(range.location + range.length, length)
        guard let session, let text = session.imeText(start: start, end: end) else { return nil }
        // Rust moves a start on a pair's second half back to its first half.
        let movedBack = start > 0 && start < end && session.startsSurrogatePair(at: start - 1)
        actualRange?.pointee = NSRange(location: movedBack ? start - 1 : start, length: text.utf16.count)
        return NSAttributedString(string: text)
    }

    /// The box of the part of `range` on its first line, in screen points, for the candidate
    /// window; `.zero` when Rust gives none. `actualRange` is the range asked, held to the text.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let range = Self.checked(range), let length = session?.editorInfo()?.length else { return .zero }
        let start = min(range.location, length)
        let end = min(range.location + range.length, length)
        actualRange?.pointee = NSRange(location: start, length: end - start)
        guard let box = session?.imeRect(start: start, end: end), let window else { return .zero }
        let inView = viewRect(of: box)
        guard inView != .zero else { return .zero }
        return window.convertToScreen(convert(inView, to: nil))
    }

    /// The offset nearest to a screen point, `NSNotFound` when Rust gives none.
    func characterIndex(for point: NSPoint) -> Int {
        guard let window else { return NSNotFound }
        let inView = convert(window.convertPoint(fromScreen: point), from: nil)
        let scale = metalLayer.contentsScale
        guard scale > 0, scale.isFinite else { return NSNotFound }
        let offset = session?.imeOffset(
            xPixels: Float(inView.x * scale), yPixels: Float((bounds.height - inView.y) * scale))
        return offset ?? NSNotFound
    }

    /// Rust's box in layer pixels from the top left as a rectangle in this view's points, whose
    /// origin is the bottom left; `.zero` for a scale that is zero or not finite.
    private func viewRect(of box: FramebindRect) -> NSRect {
        let scale = metalLayer.contentsScale
        guard scale > 0, scale.isFinite else { return .zero }
        let height = CGFloat(box.h) / scale
        return NSRect(
            x: CGFloat(box.x) / scale, y: bounds.height - CGFloat(box.y) / scale - height,
            width: CGFloat(box.w) / scale, height: height)
    }
}

/// What the field asks of the text system's checks, read from Rust at each question
/// (`framebind_host_editor_info`): with no suggestions (a secret, or a field that asked for none)
/// every check is off, and Writing Tools ignore a field that asks so (a secret always does,
/// D-SEC-22). AppKit declares these as settable; a set changes nothing, since the field's config
/// decides. Whether AppKit reads them from a view that is not an `NSTextCheckingClient` is not read
/// in a run.
extension HostView: NSTextInputTraits {
    /// `.no` while the focused field asks for no suggestions, else the system's default.
    private var suggestionTrait: NSTextInputTraitType {
        let asksNone = session?.editorInfo()?.has(Int32(FRAMEBIND_EDITOR_NO_SUGGESTIONS)) ?? false
        return asksNone ? .no : .default
    }

    var autocorrectionType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var spellCheckingType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var grammarCheckingType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var smartQuotesType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var smartDashesType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var smartInsertDeleteType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var textReplacementType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var textCompletionType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    var inlinePredictionType: NSTextInputTraitType {
        get { suggestionTrait }
        set {}
    }

    @available(macOS 15.0, *)
    var writingToolsBehavior: NSWritingToolsBehavior {
        get {
            let off = session?.editorInfo()?.has(Int32(FRAMEBIND_EDITOR_NO_WRITING_TOOLS)) ?? false
            return off ? .none : .default
        }
        set {}
    }
}
#endif
