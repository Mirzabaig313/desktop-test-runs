#if os(iOS)
import FramebindHostFFI
import UIKit

/// The text input connection: a zero-size, invisible subview of `HostView` that adopts
/// `UITextInput`, so the system's keyboard, input methods, dictation and autocorrection can type
/// into the field the app has focused. It holds no text and no state of the field: every query
/// reads Rust (`framebind_host_editor_info`) and every edit goes to Rust
/// (`framebind_host_ime_edit`).
///
/// It is first responder while a field has the focus (the scene delegate's request drain makes it
/// so). Positions are UTF-16 offsets. A secret field's text is never here: the queries answer
/// bullets, and the `[UInt16]` this view makes for an edit is zeroed with `memset_s` right after
/// the call. A `String` cannot be wiped, so each lives for one call.
///
/// The `String` and `NSString` UIKit hands in (`insertText`, `setMarkedText`, `replace`), and the
/// keyboard's and the input method's own copies of what is typed, are out of reach: this view
/// cannot wipe them.
///
/// The text queries and the geometry (`text(in:)`, `firstRect`, `caretRect`, the point lookups)
/// read Rust too (`framebind_host_ime_text`, `framebind_host_ime_rect`,
/// `framebind_host_ime_offset_at`): the input method places its candidate window by them, and
/// the tokenizer moves by words through `text(in:)`. Rust answers in window pixels; this view
/// sits at the host view's origin, so a box is the host view's in points, divided by the layer's
/// scale. A secret field answers bullets, its row with no x and no width, and its selection's end.
final class KeyInputView: UIView, UITextInput {
    /// The host session, set by the scene delegate.
    weak var session: HostSession?

    /// Runs the after-call step with the frame bit of the call just made: the request drain, the
    /// frame, the Back state.
    var afterCall: ((Bool) -> Void)?

    /// Sends a hardware key press to Rust (`framebind_host_key`): true when the app took it.
    var onKey: ((KeySample) -> Bool)?

    /// Told when this view becomes or stops being first responder, for `framebind_host_text_view`.
    var onHeld: ((Bool) -> Void)?

    /// Told when the system took the keyboard away and the drain did not ask for it: the host view
    /// takes it back, so keys still reach the app.
    var onLostKeyboard: (() -> Void)?

    /// Set by the drain around its own resign (the field lost the focus in the app).
    var resigningForHost = false

    /// The keys held down, shared with the host view.
    private let heldKeys: HeldKeys

    /// The system's calls into this view that are running. The requests such a call causes are
    /// not told back to the system (it expects to hear only of changes it did not make).
    private var systemCalls = 0

    var isInSystemCall: Bool { systemCalls > 0 }

    init(heldKeys: HeldKeys) {
        self.heldKeys = heldKeys
        super.init(frame: .zero)
        alpha = 0
        isAccessibilityElement = false
        accessibilityElementsHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("KeyInputView is made in code")
    }

    // MARK: first responder

    /// See `HostView.isCovered`, which sets it.
    var isCovered = false

    /// True while a field has the focus in the app and no cover hides the app for a capture.
    override var canBecomeFirstResponder: Bool { !isCovered && session?.editorInfo() != nil }

    /// Becoming first responder anew is a new keyboard connection: Rust finishes any composition
    /// and closes any open batch first.
    override func becomeFirstResponder() -> Bool {
        // Already first responder (a tap on the focused field asks to show the keyboard again):
        // nothing is a new connection, and a reset here would end Rust's composition without
        // telling `inputDelegate`, so an input method would keep its marked text and type it twice.
        if isFirstResponder { return true }
        guard canBecomeFirstResponder else { return false }
        reset()
        let became = super.becomeFirstResponder()
        if became { onHeld?(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned {
            heldKeys.releaseAll()
            onHeld?(false)
            if !resigningForHost { onLostKeyboard?() }
        }
        return resigned
    }

    // MARK: hardware keys

    /// The same path as the host view's: Rust says whether the app took the press, and the rest go
    /// to the text system, which types them through `insertText` and the other members below.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        // `onKey` runs the after-call step, which can move the first responder; no access to
        // `heldKeys` is open while it runs.
        let begins = KeyPress.begin(presses) { onKey?($0) ?? false }
        let rest = heldKeys.record(begins)
        if !rest.isEmpty { super.pressesBegan(rest, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let rest = heldKeys.end(presses)
        if !rest.isEmpty { super.pressesEnded(rest, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let rest = heldKeys.end(presses)
        if !rest.isEmpty { super.pressesCancelled(rest, with: event) }
    }

    // MARK: menu actions

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        guard let info = session?.editorInfo() else { return false }
        switch action {
        case #selector(UIResponderStandardEditActions.copy(_:)),
            #selector(UIResponderStandardEditActions.cut(_:)):
            return info.selectionStart != info.selectionEnd
        case #selector(UIResponderStandardEditActions.paste(_:)):
            // `hasStrings` reads no content, so it asks the user nothing.
            return UIPasteboard.general.hasStrings
        case #selector(UIResponderStandardEditActions.selectAll(_:)):
            return info.length > 0 && !(info.selectionStart == 0 && info.selectionEnd == info.length)
        default:
            return super.canPerformAction(action, withSender: sender)
        }
    }

    override func cut(_ sender: Any?) { menu(FRAMEBIND_MENU_CUT) }
    override func copy(_ sender: Any?) { menu(FRAMEBIND_MENU_COPY) }
    override func paste(_ sender: Any?) { menu(FRAMEBIND_MENU_PASTE) }
    override func selectAll(_ sender: Any?) { menu(FRAMEBIND_MENU_SELECT_ALL) }

    private func menu(_ action: Int32) {
        systemCall { send(op: FRAMEBIND_EDIT_MENU, a: action) }
    }

    // MARK: running calls

    /// Runs `body` as one of the system's calls into this view.
    private func systemCall(_ body: () -> Void) {
        systemCalls += 1
        defer { systemCalls -= 1 }
        body()
    }

    /// One edit with no text, then the after-call step.
    private func send(op: Int32, a: Int32 = 0, b: Int = 0) {
        let wanted = session?.imeEdit(op: op, units: [], a: Int64(a), b: Int64(b)) ?? false
        afterCall?(wanted)
    }

    /// One text, its array zeroed once the call returns, in place of `start..<end` (the composition or
    /// the selection with -1 and -1), then a part of a marked text selected. One call into Rust, which
    /// stops when the app moves the focus in the middle. True when a frame is wanted.
    private func sendText(
        op: Int32, _ text: String, start: Int = -1, end: Int = -1, selectStart: Int = -1, selectEnd: Int = -1
    ) -> Bool {
        var units = Array(text.utf16)
        let wanted =
            session?.imeReplace(
                op: op, units: units, start: start, end: end, selectStart: selectStart, selectEnd: selectEnd)
            ?? false
        units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) }
        return wanted
    }

    private func sendRange(start: Int, end: Int) {
        let wanted =
            session?.imeEdit(
                op: Int32(FRAMEBIND_EDIT_SET_SELECTION), units: [], a: Int64(start), b: Int64(end)) ?? false
        afterCall?(wanted)
    }

    private var length: Int { session?.editorInfo()?.length ?? 0 }

    // MARK: UITextInputTraits

    var keyboardType: UIKeyboardType = .default
    var returnKeyType: UIReturnKeyType = .default
    var autocapitalizationType: UITextAutocapitalizationType = .none
    var autocorrectionType: UITextAutocorrectionType = .default
    var spellCheckingType: UITextSpellCheckingType = .default
    var smartQuotesType: UITextSmartQuotesType = .default
    var smartDashesType: UITextSmartDashesType = .default
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .default
    var isSecureTextEntry = false
    var enablesReturnKeyAutomatically = false
    var textContentType: UITextContentType! = nil
    private var inlinePredictionOff = false
    private var writingToolsOff = false

    @available(iOS 17.0, *)
    var inlinePredictionType: UITextInlinePredictionType {
        get { inlinePredictionOff ? .no : .default }
        set { inlinePredictionOff = newValue == .no }
    }

    @available(iOS 18.0, *)
    var writingToolsBehavior: UIWritingToolsBehavior {
        get { writingToolsOff ? .none : .default }
        set { writingToolsOff = newValue == .none }
    }

    /// Sets the traits from what the focused field asks (`framebind_host_editor_info`). It touches
    /// no text. UIKit reads them when this view becomes first responder and again after
    /// `reloadInputViews()`.
    func applyTraits() {
        guard let info = session?.editorInfo() else { return }
        keyboardType = Self.keyboard(info.keyboard)
        returnKeyType = Self.returnKey(info.returnKey)
        autocapitalizationType = Self.capitals(info.capitalize)
        isSecureTextEntry = info.has(Int32(FRAMEBIND_EDITOR_SECURE))
        let plain: Bool = !info.has(Int32(FRAMEBIND_EDITOR_NO_SUGGESTIONS))
        autocorrectionType = plain ? .default : .no
        spellCheckingType = plain ? .default : .no
        smartQuotesType = plain ? .default : .no
        smartDashesType = plain ? .default : .no
        smartInsertDeleteType = plain ? .default : .no
        textContentType = Self.contentType(session?.contentType() ?? Int32(FRAMEBIND_CONTENT_NONE))
        enablesReturnKeyAutomatically = false
        if #available(iOS 17.0, *) {
            inlinePredictionType = plain ? .default : .no
        }
        if #available(iOS 18.0, *) {
            writingToolsBehavior = info.has(Int32(FRAMEBIND_EDITOR_NO_WRITING_TOOLS)) ? .none : .default
        }
    }

    private static func keyboard(_ code: Int32) -> UIKeyboardType {
        switch code {
        case Int32(FRAMEBIND_KEYBOARD_EMAIL): return .emailAddress
        case Int32(FRAMEBIND_KEYBOARD_URL): return .URL
        case Int32(FRAMEBIND_KEYBOARD_NUMBERS): return .numbersAndPunctuation
        case Int32(FRAMEBIND_KEYBOARD_ASCII): return .asciiCapable
        default: return .default
        }
    }

    private static func returnKey(_ code: Int32) -> UIReturnKeyType {
        switch code {
        case Int32(FRAMEBIND_RETURN_DONE): return .done
        case Int32(FRAMEBIND_RETURN_NEXT): return .next
        case Int32(FRAMEBIND_RETURN_GO): return .go
        case Int32(FRAMEBIND_RETURN_SEARCH): return .search
        case Int32(FRAMEBIND_RETURN_SEND): return .send
        default: return .default
        }
    }

    private static func capitals(_ code: Int32) -> UITextAutocapitalizationType {
        switch code {
        case Int32(FRAMEBIND_CAPITALIZE_SENTENCES): return .sentences
        case Int32(FRAMEBIND_CAPITALIZE_WORDS): return .words
        default: return .none
        }
    }

    /// What the field's text is, for AutoFill; nil for a field with no hint, which is what UIKit
    /// takes for a field that says nothing.
    private static func contentType(_ code: Int32) -> UITextContentType? {
        switch code {
        case Int32(FRAMEBIND_CONTENT_USERNAME): return .username
        case Int32(FRAMEBIND_CONTENT_PASSWORD): return .password
        case Int32(FRAMEBIND_CONTENT_NEW_PASSWORD): return .newPassword
        case Int32(FRAMEBIND_CONTENT_ONE_TIME_CODE): return .oneTimeCode
        case Int32(FRAMEBIND_CONTENT_EMAIL): return .emailAddress
        case Int32(FRAMEBIND_CONTENT_NAME): return .name
        case Int32(FRAMEBIND_CONTENT_GIVEN_NAME): return .givenName
        case Int32(FRAMEBIND_CONTENT_FAMILY_NAME): return .familyName
        case Int32(FRAMEBIND_CONTENT_PHONE): return .telephoneNumber
        case Int32(FRAMEBIND_CONTENT_STREET_ADDRESS): return .fullStreetAddress
        case Int32(FRAMEBIND_CONTENT_CITY): return .addressCity
        case Int32(FRAMEBIND_CONTENT_POSTAL_CODE): return .postalCode
        case Int32(FRAMEBIND_CONTENT_COUNTRY): return .countryName
        default: return nil
        }
    }

    // MARK: the drain's calls

    /// The field changed (a move to another field, or its config or text changed in the app): the
    /// system hears of a text change, reads the traits again when `reloadKeyboard`, and Rust is
    /// told of a new connection.
    func restartInput(reloadKeyboard: Bool) {
        inputDelegate?.textWillChange(self)
        applyTraits()
        if reloadKeyboard { reloadInputViews() }
        reset()
        inputDelegate?.textDidChange(self)
    }

    /// Tells Rust of a new keyboard connection: it finishes any composition and closes any batch.
    private func reset() {
        let wanted = session?.imeEdit(op: Int32(FRAMEBIND_EDIT_RESET), units: []) ?? false
        afterCall?(wanted)
    }

    /// The selection moved in the app, not by the system.
    func selectionChangedInApp() {
        inputDelegate?.selectionWillChange(self)
        inputDelegate?.selectionDidChange(self)
    }

    // MARK: UIKeyInput

    var hasText: Bool { length > 0 }

    /// A newline in a one-line field is the Return key's action; any other text is committed.
    func insertText(_ text: String) {
        systemCall {
            guard let info = session?.editorInfo() else { return }
            if text == "\n", !info.has(Int32(FRAMEBIND_EDITOR_MULTILINE)) {
                send(op: Int32(FRAMEBIND_EDIT_ACTION), a: info.returnKey)
                return
            }
            afterCall?(sendText(op: Int32(FRAMEBIND_EDIT_COMMIT), text))
        }
    }

    /// A soft Backspace: the app deletes by grapheme and deletes a selection.
    func deleteBackward() {
        systemCall {
            let sample = KeySample(
                key: Int32(FRAMEBIND_KEY_BACKSPACE), character: 0, modifiers: 0, isRepeat: false, soft: true)
            let answer = session?.key(sample)
            afterCall?(answer?.frame ?? false)
        }
    }

    // MARK: UITextInput: the text

    /// The field's text of `range` (bullets for a secret), at most `FRAMEBIND_MAX_IME_QUERY_UNITS`
    /// units from its start (one more when it starts inside a surrogate pair). An empty range
    /// answers "" without asking Rust; nil when Rust refuses (no field has the focus).
    func text(in range: UITextRange) -> String? {
        guard let range = range as? FramebindTextRange else { return nil }
        return session?.imeText(start: range.startOffset, end: range.endOffset)
    }

    /// The range is replaced in one call (autocorrection, a suggestion, dictation's corrections).
    func replace(_ range: UITextRange, withText text: String) {
        guard let range = range as? FramebindTextRange else { return }
        systemCall {
            let wanted = sendText(
                op: Int32(FRAMEBIND_EDIT_COMMIT), text, start: range.startOffset, end: range.endOffset)
            afterCall?(wanted)
        }
    }

    var selectedTextRange: UITextRange? {
        get {
            guard let info = session?.editorInfo() else { return nil }
            return FramebindTextRange(start: info.selectionStart, end: info.selectionEnd)
        }
        set {
            guard let range = newValue as? FramebindTextRange else { return }
            systemCall { sendRange(start: range.startOffset, end: range.endOffset) }
        }
    }

    var markedTextRange: UITextRange? {
        guard let composing = session?.editorInfo()?.composing else { return nil }
        return FramebindTextRange(start: composing.start, end: composing.end)
    }

    /// Not used: the framework underlines composing text itself.
    var markedTextStyle: [NSAttributedString.Key: Any]?

    /// The marked text becomes the composing text with the caret after it. A selection inside the
    /// marked text (an input method's cursor in the middle of its candidate) goes with it.
    func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        systemCall {
            let text = markedText ?? ""
            let inside = Self.isInside(selectedRange, of: text.utf16.count)
            let wanted = sendText(
                op: Int32(FRAMEBIND_EDIT_COMPOSE), text,
                selectStart: inside ? selectedRange.location : -1,
                selectEnd: inside ? selectedRange.location + selectedRange.length : -1)
            afterCall?(wanted)
        }
    }

    /// Whether `range` lies in a marked text of `marked` units and does not end at its end.
    private static func isInside(_ range: NSRange, of marked: Int) -> Bool {
        guard range.location != NSNotFound, range.location >= 0, range.length >= 0 else { return false }
        let (end, overflow) = range.location.addingReportingOverflow(range.length)
        return !overflow && end <= marked && !(range.location == marked && range.length == 0)
    }

    func unmarkText() {
        systemCall { send(op: Int32(FRAMEBIND_EDIT_FINISH_COMPOSING)) }
    }

    // MARK: UITextInput: positions

    var beginningOfDocument: UITextPosition { FramebindTextPosition(0) }
    var endOfDocument: UITextPosition { FramebindTextPosition(length) }

    func textRange(from fromPosition: UITextPosition, to toPosition: UITextPosition) -> UITextRange? {
        guard let from = fromPosition as? FramebindTextPosition, let to = toPosition as? FramebindTextPosition
        else { return nil }
        return FramebindTextRange(start: from.offset, end: to.offset)
    }

    func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
        guard let from = position as? FramebindTextPosition,
            let moved = TextOffsets.moved(from.offset, by: offset, length: length)
        else { return nil }
        return FramebindTextPosition(moved)
    }

    func position(from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int)
        -> UITextPosition?
    {
        self.position(from: position, offset: TextOffsets.delta(offset, direction: direction))
    }

    func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
        guard let first = position as? FramebindTextPosition, let second = other as? FramebindTextPosition
        else { return .orderedSame }
        return TextOffsets.compare(first.offset, second.offset)
    }

    func offset(from: UITextPosition, to toPosition: UITextPosition) -> Int {
        guard let first = from as? FramebindTextPosition, let second = toPosition as? FramebindTextPosition
        else { return 0 }
        return second.offset - first.offset
    }

    func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        guard let range = range as? FramebindTextRange else { return nil }
        switch direction {
        case .left, .up: return FramebindTextPosition(range.startOffset)
        default: return FramebindTextPosition(range.endOffset)
        }
    }

    func characterRange(byExtending position: UITextPosition, in direction: UITextLayoutDirection)
        -> UITextRange?
    {
        guard let from = position as? FramebindTextPosition else { return nil }
        switch direction {
        case .left, .up: return FramebindTextRange(start: 0, end: from.offset)
        default: return FramebindTextRange(start: from.offset, end: length)
        }
    }

    // MARK: UITextInput: the rest

    weak var inputDelegate: UITextInputDelegate?

    private lazy var stringTokenizer = UITextInputStringTokenizer(textInput: self)
    var tokenizer: UITextInputTokenizer { stringTokenizer }

    /// Left to right only: the framework has no bidirectional text.
    func baseWritingDirection(for position: UITextPosition, in direction: UITextStorageDirection)
        -> NSWritingDirection
    {
        .leftToRight
    }

    func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    // MARK: UITextInput: geometry

    /// Physical pixels per point: the scale of the host view's Metal layer, the one touches and frames
    /// use. Nil without a host view, and for a scale that is zero or not finite.
    private var pixelScale: CGFloat? {
        guard let scale = (superview as? HostView)?.pixelsPerPoint, scale > 0, scale.isFinite else { return nil }
        return scale
    }

    /// Rust's box in window pixels as a rectangle in this view's points: through the host view,
    /// whose origin is the window's.
    private func points(_ rect: FramebindRect) -> CGRect {
        guard let scale = pixelScale, let host = superview else { return .zero }
        let inHost = CGRect(
            x: CGFloat(rect.x) / scale, y: CGFloat(rect.y) / scale,
            width: CGFloat(rect.w) / scale, height: CGFloat(rect.h) / scale)
        return convert(inHost, from: host)
    }

    /// The box of the part of `range` on its first line, for the candidate window and dictation's
    /// place; `.zero` when Rust gives none.
    func firstRect(for range: UITextRange) -> CGRect {
        guard let range = range as? FramebindTextRange,
            let rect = session?.imeRect(start: range.startOffset, end: range.endOffset)
        else { return .zero }
        return points(rect)
    }

    /// The caret's box at `position`; `.zero` when Rust gives none.
    func caretRect(for position: UITextPosition) -> CGRect {
        guard let position = position as? FramebindTextPosition,
            let rect = session?.imeRect(start: position.offset, end: position.offset)
        else { return .zero }
        return points(rect)
    }

    /// Empty: the framework draws its own selection and handles.
    func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }

    /// The offset nearest to `point` (in this view's points), or nil when Rust gives none.
    private func offset(at point: CGPoint) -> Int? {
        guard let scale = pixelScale, let host = superview else { return nil }
        let inHost = convert(point, to: host)
        return session?.imeOffset(xPixels: Float(inHost.x * scale), yPixels: Float(inHost.y * scale))
    }

    func closestPosition(to point: CGPoint) -> UITextPosition? {
        offset(at: point).map { FramebindTextPosition($0) }
    }

    /// The nearest position, held to `range`.
    func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
        guard let range = range as? FramebindTextRange, let found = offset(at: point) else { return nil }
        return FramebindTextPosition(min(max(found, range.startOffset), range.endOffset))
    }

    /// The character after the nearest position, or an empty range at the text's end. A surrogate
    /// pair (an emoji) is one character: the range then ends after its second half. Composed
    /// characters of several code points (a ZWJ sequence, a combining mark) are not joined.
    func characterRange(at point: CGPoint) -> UITextRange? {
        guard let found = offset(at: point) else { return nil }
        let step = (session?.startsSurrogatePair(at: found) ?? false) ? 2 : 1
        let end = TextOffsets.moved(found, by: step, length: length) ?? found
        return FramebindTextRange(start: found, end: end)
    }
}
#endif
