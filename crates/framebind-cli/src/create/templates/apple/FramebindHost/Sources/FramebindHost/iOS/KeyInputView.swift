#if os(iOS)
import FramebindHostFFI
import UIKit

/// The text input of the app: an invisible view that is first responder while a field has the
/// focus. Through it the keyboard, input methods, dictation and AutoFill type into the app's field.
///
/// It holds no text: every query reads Rust and every edit goes to Rust. Positions are UTF-16
/// offsets. For a secret field Rust answers bullets, a box without x and width, and the end of the
/// selection. The arrays made here are wiped after each call. The strings UIKit hands in cannot be
/// wiped.
final class KeyInputView: UIView, UITextInput {
    weak var session: HostSession?

    /// Runs after each call into the host, with whether a frame is wanted.
    var afterCall: ((Bool) -> Void)?

    /// True when the app took the key.
    var onKey: ((KeySample) -> Bool)?

    /// This view became or stopped being the first responder.
    var onHeld: ((Bool) -> Void)?

    /// The system took the keyboard away, and not the app.
    var onLostKeyboard: (() -> Void)?

    /// True while the request drain resigns this view.
    var resigningForHost = false

    private let heldKeys: HeldKeys

    /// How many of the system's calls are running. The changes they make are not reported back to
    /// it.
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

    // MARK: First responder

    /// See `HostView.isCovered`.
    var isCovered = false

    override var canBecomeFirstResponder: Bool { !isCovered && session?.editorInfo() != nil }

    /// A new keyboard connection, for which Rust ends the composition of the last one.
    override func becomeFirstResponder() -> Bool {
        // A tap on the focused field asks for the keyboard again. A reset would end Rust's
        // composition behind the input method's back, which would then type its text twice.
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

    // MARK: Hardware keys

    /// A key the app takes stops here. The rest go to the text system, which types them.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        // `onKey` can move the first responder, whose `resignFirstResponder` also changes
        // `heldKeys`.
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

    // MARK: Edit menu

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        guard let session, let info = session.editorInfo() else { return false }
        let isEnabled = { (bit: Int32) in session.menuEnabled & UInt32(bit) != 0 }
        switch action {
        case #selector(UIResponderStandardEditActions.cut(_:)):
            return isEnabled(Int32(FRAMEBIND_MENU_ENABLED_CUT))
        case #selector(UIResponderStandardEditActions.copy(_:)):
            return isEnabled(Int32(FRAMEBIND_MENU_ENABLED_COPY))
        case #selector(UIResponderStandardEditActions.paste(_:)):
            // `hasStrings` reads no content, so iOS does not ask the user.
            return isEnabled(Int32(FRAMEBIND_MENU_ENABLED_PASTE)) && UIPasteboard.general.hasStrings
        case #selector(UIResponderStandardEditActions.selectAll(_:)):
            let isAllSelected = info.selectionStart == 0 && info.selectionEnd == info.length
            return isEnabled(Int32(FRAMEBIND_MENU_ENABLED_SELECT_ALL)) && !isAllSelected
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

    // MARK: Calls into Rust

    private func systemCall(_ body: () -> Void) {
        systemCalls += 1
        defer { systemCalls -= 1 }
        body()
    }

    private func send(op: Int32, a: Int32 = 0, b: Int = 0) {
        let wanted = session?.imeEdit(op: op, units: [], a: Int64(a), b: Int64(b)) ?? false
        afterCall?(wanted)
    }

    /// Puts one text in place of `start..<end`, or of the composition or the selection for -1 and
    /// -1. True when a frame is wanted.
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

    /// Takes the traits from the focused field. UIKit reads them when this view becomes first
    /// responder and after `reloadInputViews()`.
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

    /// Nil for a field without an autofill hint.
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

    // MARK: Calls from the request drain

    /// The app moved the focus to another field, or changed the focused field's settings or text.
    /// The order is UIKit's: the text change goes around the new traits.
    func restartInput(reloadKeyboard: Bool) {
        inputDelegate?.textWillChange(self)
        applyTraits()
        if reloadKeyboard { reloadInputViews() }
        reset()
        inputDelegate?.textDidChange(self)
    }

    /// Starts a new keyboard connection: Rust ends the composition and the batch.
    private func reset() {
        let wanted = session?.imeEdit(op: Int32(FRAMEBIND_EDIT_RESET), units: []) ?? false
        afterCall?(wanted)
    }

    func selectionChangedInApp() {
        inputDelegate?.selectionWillChange(self)
        inputDelegate?.selectionDidChange(self)
    }

    // MARK: UIKeyInput

    var hasText: Bool { length > 0 }

    /// A newline in a one-line field runs the Return key's action.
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

    func deleteBackward() {
        systemCall {
            let sample = KeySample(
                key: Int32(FRAMEBIND_KEY_BACKSPACE), character: 0, modifiers: 0, isRepeat: false, soft: true)
            let answer = session?.key(sample)
            afterCall?(answer?.frame ?? false)
        }
    }

    // MARK: UITextInput, text

    /// Bullets for a secret, cut to `FRAMEBIND_MAX_IME_QUERY_UNITS`. Nil without a focused field.
    func text(in range: UITextRange) -> String? {
        guard let range = range as? FramebindTextRange else { return nil }
        return session?.imeText(start: range.startOffset, end: range.endOffset)
    }

    /// Autocorrection, suggestions and dictation change text with this.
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

    /// Not used, since the app underlines composing text itself.
    var markedTextStyle: [NSAttributedString.Key: Any]?

    /// Sets the composing text. A selection in the middle of it goes along, and the caret is at its
    /// end otherwise.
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

    private static func isInside(_ range: NSRange, of marked: Int) -> Bool {
        guard range.location != NSNotFound, range.location >= 0, range.length >= 0 else { return false }
        let (end, overflow) = range.location.addingReportingOverflow(range.length)
        return !overflow && end <= marked && !(range.location == marked && range.length == 0)
    }

    func unmarkText() {
        systemCall { send(op: Int32(FRAMEBIND_EDIT_FINISH_COMPOSING)) }
    }

    // MARK: UITextInput, positions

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

    // MARK: UITextInput, tokenizer and direction

    weak var inputDelegate: UITextInputDelegate?

    private lazy var stringTokenizer = UITextInputStringTokenizer(textInput: self)
    var tokenizer: UITextInputTokenizer { stringTokenizer }

    /// The framework lays text out from left to right only.
    func baseWritingDirection(for position: UITextPosition, in direction: UITextStorageDirection)
        -> NSWritingDirection
    {
        .leftToRight
    }

    func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    // MARK: UITextInput, geometry

    /// Nil without a host view and for a scale that is not usable.
    private var pixelScale: CGFloat? {
        guard let scale = (superview as? HostView)?.pixelsPerPoint, scale > 0, scale.isFinite else { return nil }
        return scale
    }

    /// Rust's box in this view's points.
    private func points(_ rect: FramebindRect) -> CGRect {
        guard let scale = pixelScale, let host = superview else { return .zero }
        let inHost = CGRect(
            x: CGFloat(rect.x) / scale, y: CGFloat(rect.y) / scale,
            width: CGFloat(rect.w) / scale, height: CGFloat(rect.h) / scale)
        return convert(inHost, from: host)
    }

    /// The box of the first line of `range`. The candidate window opens there.
    func firstRect(for range: UITextRange) -> CGRect {
        guard let range = range as? FramebindTextRange,
            let rect = session?.imeRect(start: range.startOffset, end: range.endOffset)
        else { return .zero }
        return points(rect)
    }

    func caretRect(for position: UITextPosition) -> CGRect {
        guard let position = position as? FramebindTextPosition,
            let rect = session?.imeRect(start: position.offset, end: position.offset)
        else { return .zero }
        return points(rect)
    }

    /// Empty, since the app draws its own selection and handles.
    func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }

    private func offset(at point: CGPoint) -> Int? {
        guard let scale = pixelScale, let host = superview else { return nil }
        let inHost = convert(point, to: host)
        return session?.imeOffset(xPixels: Float(inHost.x * scale), yPixels: Float(inHost.y * scale))
    }

    func closestPosition(to point: CGPoint) -> UITextPosition? {
        offset(at: point).map { FramebindTextPosition($0) }
    }

    func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
        guard let range = range as? FramebindTextRange, let found = offset(at: point) else { return nil }
        return FramebindTextPosition(min(max(found, range.startOffset), range.endOffset))
    }

    /// The character after the nearest position, or an empty range at the end of the text. A
    /// surrogate pair counts as one character. Emoji and letters of several code points are not
    /// joined.
    func characterRange(at point: CGPoint) -> UITextRange? {
        guard let found = offset(at: point) else { return nil }
        let step = (session?.startsSurrogatePair(at: found) ?? false) ? 2 : 1
        let end = TextOffsets.moved(found, by: step, length: length) ?? found
        return FramebindTextRange(start: found, end: end)
    }
}
#endif
