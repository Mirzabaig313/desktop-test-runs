#if os(macOS)
import AppKit
import FramebindHostFFI

/// The text input of a native Mac app. The host view itself is the `NSTextInputClient`, so input
/// methods, their candidate window and the press-and-hold accents work in the app's fields.
///
/// It holds no text: every query reads Rust and every edit goes to Rust. For a secret field Rust
/// answers bullets, a box without x and width, and the end of the selection. The arrays made here
/// are wiped after each call. The strings AppKit hands in cannot be wiped.
extension HostView: NSTextInputClient {
    // MARK: Keys

    /// Hands a key that Rust passed on to the input method. True when it went there, which needs a
    /// focused field. Command keys go on to AppKit, except Command-V when the menu bar has no Paste
    /// item.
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
        // One key can bring several calls. When the first makes the app move the focus, the rest
        // belongs to the field before and is dropped.
        keyLeftItsField = false
        isInterpretingKey = true
        interpretKeyEvents([event])
        isInterpretingKey = false
        if keyLeftItsField { discardInputMethodText() }
        keyLeftItsField = false
        return true
    }

    /// The paste action of the menu and of Command-V. Only the user can cause it, so the request
    /// drain may read the pasteboard while it runs.
    @objc func paste(_ sender: Any?) {
        pasteActionRuns = true
        defer { pasteActionRuns = false }
        systemCall { perform(.paste) }
    }

    // MARK: Calls into Rust

    /// Runs one of the text system's calls. The changes it makes are not reported back to the input
    /// method.
    func systemCall(_ body: () -> Void) {
        systemCalls += 1
        defer { systemCalls -= 1 }
        body()
    }

    var isInSystemCall: Bool { systemCalls > 0 }

    private func send(op: Int32, a: Int64 = 0, b: Int64 = 0) {
        let wanted = session?.imeEdit(op: op, units: [], a: a, b: b) ?? false
        afterCall?(wanted)
    }

    /// Puts one text in place of `replacement`, or of the composition or the selection when AppKit
    /// gave none. An accent from the press-and-hold menu replaces the letter before the caret.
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

    private static func ends(_ range: NSRange?) -> (start: Int, end: Int) {
        guard let range else { return (-1, -1) }
        return (range.location, range.location + range.length)
    }

    /// Nil for `NSNotFound` and for a range whose end overflows.
    private static func checked(_ range: NSRange) -> NSRange? {
        guard range.location != NSNotFound, range.location >= 0, range.length >= 0 else { return nil }
        let (_, overflow) = range.location.addingReportingOverflow(range.length)
        return overflow ? nil : range
    }

    private static func plainText(_ string: Any) -> String? {
        if let attributed = string as? NSAttributedString { return attributed.string }
        return string as? String
    }

    // MARK: NSTextInputClient, edits

    /// A newline in a one-line field runs the Return key's action.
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

    /// Sets the composing text. A selection in the middle of it goes along, and the caret is at its
    /// end otherwise.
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

    /// Return and Backspace go to the app. Every other command goes up the responder chain, which
    /// beeps when nothing takes it.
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

    // MARK: NSTextInputClient, queries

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

    /// Empty, since the app underlines composing text itself.
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    /// The field's text of `range`, or bullets for a secret, cut to
    /// `FRAMEBIND_MAX_IME_QUERY_UNITS`. `actualRange` says which units came.
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let range = Self.checked(range), let length = session?.editorInfo()?.length else { return nil }
        let start = min(range.location, length)
        let end = min(range.location + range.length, length)
        guard let session, let text = session.imeText(start: start, end: end) else { return nil }
        // Rust moves a start inside a surrogate pair back by one.
        let movedBack = start > 0 && start < end && session.startsSurrogatePair(at: start - 1)
        actualRange?.pointee = NSRange(location: movedBack ? start - 1 : start, length: text.utf16.count)
        return NSAttributedString(string: text)
    }

    /// The box of the first line of `range`, in screen points. The candidate window opens there.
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

    func characterIndex(for point: NSPoint) -> Int {
        guard let window else { return NSNotFound }
        let inView = convert(window.convertPoint(fromScreen: point), from: nil)
        let scale = metalLayer.contentsScale
        guard scale > 0, scale.isFinite else { return NSNotFound }
        let offset = session?.imeOffset(
            xPixels: Float(inView.x * scale), yPixels: Float((bounds.height - inView.y) * scale))
        return offset ?? NSNotFound
    }

    /// Rust's box in this view's points. Rust counts from the top left and AppKit from the bottom
    /// left.
    private func viewRect(of box: FramebindRect) -> NSRect {
        let scale = metalLayer.contentsScale
        guard scale > 0, scale.isFinite else { return .zero }
        let height = CGFloat(box.h) / scale
        return NSRect(
            x: CGFloat(box.x) / scale, y: bounds.height - CGFloat(box.y) / scale - height,
            width: CGFloat(box.w) / scale, height: height)
    }
}

/// Turns the text system's checks off for a secret field and for a field that asks for no
/// suggestions. A field can refuse Writing Tools too, and a secret always does. The setters do
/// nothing, since the field decides. Not checked: whether AppKit reads these traits from a view that
/// is no `NSTextCheckingClient`.
extension HostView: NSTextInputTraits {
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
