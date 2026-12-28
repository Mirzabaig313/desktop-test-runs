import FramebindHostFFI
import Foundation

/// One touch for `framebind_host_touch`, in physical pixels.
struct TouchSample {
    let phase: Int32
    let id: Int32
    let kind: Int32
    let xPixels: Float
    let yPixels: Float
    let timeNanoseconds: Int64
    let first: Bool
}

/// One wheel notch or trackpad scroll phase for `framebind_host_scroll`, in physical pixels. The
/// deltas are the way the content moves.
struct ScrollSample {
    let phase: Int32
    let xPixels: Float
    let yPixels: Float
    let dxPixels: Float
    let dyPixels: Float
    let vxPixels: Float
    let vyPixels: Float
    let timeNanoseconds: Int64
}

/// One key press for `framebind_host_key`. `soft` is true for a Backspace the text system makes.
struct KeySample {
    let key: Int32
    let character: UInt32
    let modifiers: Int32
    let isRepeat: Bool
    let soft: Bool
}

/// One platform request. The header says what `numbers` holds for each kind.
struct HostRequest {
    let kind: Int32
    let flags: UInt32
    let numbers: (Int64, Int64, Int64, Int64)
    let textUnits: Int

    var traitsChanged: Bool { flags & UInt32(FRAMEBIND_REQUEST_TRAITS_CHANGED) != 0 }

    /// For a copy only.
    var isSensitive: Bool { numbers.0 == 1 }

    /// For a copy and a clear only.
    var serial: Int64 { numbers.1 }
}

/// What the focused field asks of the keyboard, and its selection. Offsets are UTF-16 units.
struct EditorInfo {
    let keyboard: Int32
    let returnKey: Int32
    let capitalize: Int32
    let flags: UInt32
    let selectionStart: Int
    let selectionEnd: Int
    let composingStart: Int
    let composingEnd: Int
    let length: Int

    var composing: (start: Int, end: Int)? {
        composingStart >= 0 && composingEnd >= composingStart ? (composingStart, composingEnd) : nil
    }

    func has(_ flag: Int32) -> Bool { flags & UInt32(flag) != 0 }
}

/// Owns one `framebind_host_t` and wraps the calls into Rust, all on the main thread. Unless a
/// method says otherwise, a true result means that a frame is wanted.
///
/// Call `destroy()` before the view that owns the layer is released: no `deinit` does it. When the
/// library has another version or the host did not start, `hasHost` is false and every call is
/// refused.
final class HostSession {
    /// Starts a check run: the app draws, then exits 0 when its frames reached the GPU, else 1.
    static let checkArgument = "--check"
    static let isCheckRun = CommandLine.arguments.contains(checkArgument)

    private static let checkTimeoutSeconds = 10.0
    private static let longestLocaleBytes = 64
    #if FRAMEBIND_LAB
        /// The time between two lab lines.
        private static let labPeriodSeconds = 4.0
    #endif

    private var handle: framebind_host_t = 0
    private var checkTimer: Timer?
    #if FRAMEBIND_LAB
        private var labTimer: Timer?
    #endif
    /// The view given to `attachAccessibility`. It is compared, never read.
    private var accessibilityView: UnsafeMutableRawPointer?
    private var checkSeconds = 0.0

    var hasHost: Bool { handle != 0 }

    /// Runs after each delivery that Rust's wake hook posted, with whether a frame is wanted.
    var onWake: ((Bool) -> Void)?

    private final class Entry {
        weak var session: HostSession?
        init(_ session: HostSession) { self.session = session }
    }

    private static var live: [framebind_host_t: Entry] = [:]

    static func session(for handle: framebind_host_t) -> HostSession? {
        live[handle]?.session
    }

    /// Rust calls this from any thread. The block looks the handle up on the main queue, so a wake
    /// after `destroy()` finds no session.
    static let wakeHook: framebind_wake_fn = { handle in
        DispatchQueue.main.async { HostSession.session(for: handle)?.deliverFromWake() }
    }

    init() {
        guard framebind_host_abi_version() == UInt32(FRAMEBIND_HOST_ABI_VERSION) else { return }
        handle = Self.createHost()
        guard handle != 0 else { return }
        _ = framebind_host_set_device(handle, Self.device)
        // Before the hook is set, which may call it at once.
        Self.live[handle] = Entry(self)
        _ = framebind_host_set_wake(handle, Self.wakeHook)
    }

    private func deliverFromWake() {
        let wanted = framebind_host_deliver(handle)
        onWake?(wanted)
    }

    /// Rust hands sensitive copies to an iPhone only. An iPhone app on a Mac would put them on the
    /// Mac's pasteboard. Before iOS 26.1 an iPhone app on visionOS counts as an iPhone.
    private static var device: Int32 {
        #if os(iOS) && !targetEnvironment(simulator)
        let info = ProcessInfo.processInfo
        if info.isiOSAppOnMac || info.isMacCatalystApp { return Int32(FRAMEBIND_DEVICE_OTHER) }
        if #available(iOS 26.1, *), info.isiOSAppOnVision { return Int32(FRAMEBIND_DEVICE_OTHER) }
        return Int32(FRAMEBIND_DEVICE_IPHONE)
        #else
        return Int32(FRAMEBIND_DEVICE_OTHER)
        #endif
    }

    private static func createHost() -> framebind_host_t {
        guard let fonts = FontDiscovery.chain() else { return 0 }
        var locale = Array((Locale.preferredLanguages.first ?? "en").utf8)
        if locale.count > longestLocaleBytes { locale = Array("en".utf8) }
        // The entries point into these buffers, which live until the call returns.
        var buffers: [UnsafeMutableBufferPointer<UInt8>] = []
        defer { buffers.forEach { $0.deallocate() } }
        func borrowed(_ bytes: [UInt8]) -> UnsafePointer<UInt8>? {
            guard !bytes.isEmpty else { return nil }
            let buffer = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: bytes.count)
            _ = buffer.initialize(from: bytes)
            buffers.append(buffer)
            return UnsafePointer(buffer.baseAddress)
        }
        var entries = fonts.map { font in
            FramebindFontEntry(
                path: borrowed(font.path),
                path_len: font.path.count,
                postscript_name: borrowed(font.postscriptName),
                postscript_name_len: font.postscriptName.count,
                kind: font.kind)
        }
        return locale.withUnsafeBufferPointer { localeBytes in
            #if FRAMEBIND_LAB
                if let lab = LabArgument.value {
                    return lab.withUnsafeBufferPointer { labBytes in
                        framebind_host_create_lab(
                            &entries, entries.count, localeBytes.baseAddress, localeBytes.count,
                            labBytes.baseAddress, labBytes.count, HostLog.callback)
                    }
                }
            #endif
            return framebind_host_create(
                &entries, entries.count, localeBytes.baseAddress, localeBytes.count,
                HostLog.callback)
        }
    }

    /// Draws into `layer`, a `CAMetalLayer`, from now on. Rust retains the layer until
    /// `enterBackground` or `destroy`.
    func attach(layer: AnyObject, widthPixels: UInt32, heightPixels: UInt32) -> Bool {
        let pointer = Unmanaged.passUnretained(layer).toOpaque()
        return framebind_host_attach_layer(handle, pointer, widthPixels, heightPixels)
    }

    func resize(widthPixels: UInt32, heightPixels: UInt32) -> Bool {
        framebind_host_resize(handle, widthPixels, heightPixels)
    }

    @discardableResult
    func config(scale: Float, fontScale: Float, weightAdjustment: Int32, dark: Bool) -> Bool {
        framebind_host_config(handle, scale, fontScale, weightAdjustment, dark)
    }

    /// A `FRAMEBIND_DENSITY_*` code.
    @discardableResult
    func setDensity(code: Int32) -> Bool {
        framebind_host_set_density(handle, code)
    }

    /// The `FRAMEBIND_DISPLAY_*` bits that are on.
    @discardableResult
    func setDisplay(flags: UInt32) -> Bool {
        framebind_host_set_display(handle, flags)
    }

    /// Whether the screen is recorded, mirrored or shared. When it answers true, ask for the cover
    /// again and draw a frame at once.
    func setCaptured(_ captured: Bool) -> Bool {
        framebind_host_set_captured(handle, captured)
    }

    /// Whether the window is the key or the main one. Only the native Mac app calls it.
    @discardableResult
    func setWindowActive(_ active: Bool) -> Bool {
        framebind_host_set_window_active(handle, active)
    }

    /// Whether the window is the key one. Only the native Mac app calls it.
    @discardableResult
    func setWindowFocused(_ focused: Bool) -> Bool {
        framebind_host_set_window_focused(handle, focused)
    }

    /// Whether a horizontal swipe with two fingers on a trackpad may go back.
    func setTrackpadBack(_ on: Bool) {
        framebind_host_trackpad_back(handle, on)
    }

    /// The page's colour as 0xRRGGBBAA, 0 without a host.
    func pageColor(dark: Bool) -> UInt32 {
        framebind_host_page_color(handle, dark)
    }

    /// The window's safe area.
    @discardableResult
    func insets(leftPixels: Int32, topPixels: Int32, rightPixels: Int32, bottomPixels: Int32) -> Bool {
        framebind_host_insets(handle, leftPixels, topPixels, rightPixels, bottomPixels)
    }

    /// Where the soft keyboard is, down from the view's top. All 0 for none.
    @discardableResult
    func keyboard(
        viewHeightPixels: Float, screenBottomPixels: Float, topPixels: Float, bottomPixels: Float
    ) -> Bool {
        framebind_host_keyboard(
            handle, viewHeightPixels, screenBottomPixels, topPixels, bottomPixels)
    }

    @discardableResult
    func frame(nowNanoseconds: Int64) -> Bool {
        framebind_host_frame(handle, nowNanoseconds)
    }

    @discardableResult
    func touch(_ sample: TouchSample) -> Bool {
        framebind_host_touch(
            handle, sample.phase, sample.id, sample.kind, sample.xPixels, sample.yPixels,
            sample.timeNanoseconds, sample.first)
    }

    /// The pointer moved with no button down.
    @discardableResult
    func hover(xPixels: Float, yPixels: Float, timeNanoseconds: Int64) -> Bool {
        framebind_host_hover(handle, xPixels, yPixels, timeNanoseconds)
    }

    @discardableResult
    func hoverEnd() -> Bool {
        framebind_host_hover_end(handle)
    }

    /// The cursor for the element under the pointer, a `FRAMEBIND_CURSOR_*` code.
    var cursor: Int32 { framebind_host_cursor(handle) }

    /// The whole click in one call, as the button goes down.
    @discardableResult
    func secondaryClick(xPixels: Float, yPixels: Float, timeNanoseconds: Int64) -> Bool {
        framebind_host_secondary_click(handle, xPixels, yPixels, timeNanoseconds)
    }

    /// The menu items that do something now, as `FRAMEBIND_MENU_ENABLED_*` bits.
    var menuEnabled: UInt32 { framebind_host_menu_enabled(handle) }

    @discardableResult
    func scroll(_ sample: ScrollSample) -> Bool {
        framebind_host_scroll(
            handle, sample.phase, sample.xPixels, sample.yPixels, sample.dxPixels, sample.dyPixels,
            sample.vxPixels, sample.vyPixels, sample.timeNanoseconds)
    }

    /// One back event, with the header's codes. True when the app handled it.
    @discardableResult
    func back(kind: Int32, fraction: Float, edge: Int32) -> Bool {
        framebind_host_back(handle, kind, fraction, edge)
    }

    /// Whether the app would handle a back now.
    var canGoBack: Bool { framebind_host_can_go_back(handle) }

    /// One phase of the pan from the left edge. True when the app handled it.
    @discardableResult
    func backSwipe(phase: Int32, dxPixels: Float, vxPixelsPerSecond: Float) -> Bool {
        framebind_host_back_swipe(handle, phase, dxPixels, vxPixelsPerSecond)
    }

    /// Whether the app took the key, and whether a frame is wanted.
    func key(_ sample: KeySample) -> (handled: Bool, frame: Bool) {
        let answer = framebind_host_key(
            handle, sample.key, sample.character, sample.modifiers, sample.isRepeat, sample.soft)
        return (answer & Int32(FRAMEBIND_KEY_HANDLED) != 0, answer & Int32(FRAMEBIND_KEY_FRAME) != 0)
    }

    /// Whether the shell's text input holds the keyboard for the focused field.
    func textView(held: Bool) {
        framebind_host_text_view(handle, held)
    }

    /// The oldest platform request, nil when none waits.
    func takeRequest() -> HostRequest? {
        var out = FramebindRequest()
        guard framebind_host_take_request(handle, &out) else { return nil }
        return HostRequest(kind: out.kind, flags: out.flags, numbers: out.numbers, textUnits: out.text_units)
    }

    /// Runs `body` with the text of the request taken last, nil when Rust holds none, and then
    /// wipes the buffer. Call it before the next `takeRequest`, which wipes Rust's copy. The
    /// `String` itself cannot be wiped.
    func withCopyText<T>(units: Int, _ body: (String) -> T) -> T? {
        guard units >= 0 else { return nil }
        var buffer = [UInt16](repeating: 0, count: units)
        defer { buffer.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        let written = buffer.withUnsafeMutableBufferPointer {
            framebind_host_request_text(handle, $0.baseAddress, $0.count)
        }
        guard written >= 0, written <= units else { return nil }
        // Read from the buffer, since a copy of the array would not be wiped.
        let text = buffer.withUnsafeBufferPointer {
            String(decoding: UnsafeBufferPointer(rebasing: $0[..<Int(written)]), as: UTF16.self)
        }
        return body(text)
    }

    /// The pasteboard took the copy with `serial`, so a cut deletes its text now.
    func copied(serial: Int64) -> Bool {
        framebind_host_copied(handle, serial)
    }

    /// Hands the pasteboard's text to the focused field. True when the field took it. A text over
    /// `FRAMEBIND_MAX_TEXT_UNITS` is refused before it is copied.
    func paste(_ text: String) -> Bool {
        guard text.utf16.count <= Int(FRAMEBIND_MAX_TEXT_UNITS) else { return false }
        var units = Array(text.utf16)
        defer { units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        return units.withUnsafeBufferPointer { framebind_host_paste(handle, $0.baseAddress, $0.count) }
    }

    /// Nil without a focused field.
    func editorInfo() -> EditorInfo? {
        var out = FramebindEditorInfo()
        guard framebind_host_editor_info(handle, &out) else { return nil }
        return EditorInfo(
            keyboard: out.keyboard, returnKey: out.return_key, capitalize: out.capitalize,
            flags: out.flags, selectionStart: Int(out.selection_start),
            selectionEnd: Int(out.selection_end), composingStart: Int(out.composing_start),
            composingEnd: Int(out.composing_end), length: Int(out.len_utf16))
    }

    /// What the focused field's text is, a `FRAMEBIND_CONTENT_*` code.
    func contentType() -> Int32 { framebind_host_content_type(handle) }

    /// One edit from the text system, a `FRAMEBIND_EDIT_*` code with its numbers. The caller wipes
    /// `units`.
    @discardableResult
    func imeEdit(op: Int32, units: [UInt16], a: Int64 = 0, b: Int64 = 0) -> Bool {
        units.withUnsafeBufferPointer { framebind_host_ime_edit(handle, op, $0.baseAddress, $0.count, a, b) }
    }

    /// Puts a text in place of `start..<end`, or of the composition or the selection for -1 and -1,
    /// and selects a part of a composed text. It is one call, so a focus that moves on the way
    /// cannot send the rest to another field. The caller wipes `units`.
    func imeReplace(
        op: Int32, units: [UInt16], start: Int = -1, end: Int = -1, selectStart: Int = -1, selectEnd: Int = -1
    ) -> Bool {
        units.withUnsafeBufferPointer {
            framebind_host_ime_replace(
                handle, op, $0.baseAddress, $0.count, Int64(start), Int64(end), Int64(selectStart),
                Int64(selectEnd))
        }
    }

    /// The focused field's text from `start` to `end`, in UTF-16 units, nil when Rust refuses. A
    /// secret field answers bullets. The extra unit is for a start inside a surrogate pair.
    func imeText(start: Int, end: Int) -> String? {
        guard start >= 0, end >= start else { return nil }
        if end == start { return "" }
        let capacity = min(end - start, Int(FRAMEBIND_MAX_IME_QUERY_UNITS)) + 1
        var units = [UInt16](repeating: 0, count: capacity)
        defer { units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        let written = units.withUnsafeMutableBufferPointer {
            framebind_host_ime_text(handle, Int64(start), Int64(end), $0.baseAddress, $0.count)
        }
        guard written >= 0, written <= capacity else { return nil }
        // Read from the buffer, since a copy of the array would not be wiped.
        return units.withUnsafeBufferPointer {
            String(decoding: UnsafeBufferPointer(rebasing: $0[..<Int(written)]), as: UTF16.self)
        }
    }

    /// Whether a surrogate pair starts at `offset`. It asks for two units, since Rust cuts an end
    /// inside a pair.
    func startsSurrogatePair(at offset: Int) -> Bool {
        guard offset >= 0, offset < Int.max - 2 else { return false }
        var units = [UInt16](repeating: 0, count: 3)
        defer { units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        let written = units.withUnsafeMutableBufferPointer {
            framebind_host_ime_text(handle, Int64(offset), Int64(offset) + 2, $0.baseAddress, $0.count)
        }
        return written >= 1 && UTF16.isLeadSurrogate(units[0])
    }

    /// The box of a UTF-16 range in physical pixels, or the caret's box for an empty range.
    func imeRect(start: Int, end: Int) -> FramebindRect? {
        var out = FramebindRect()
        guard framebind_host_ime_rect(handle, Int64(start), Int64(end), &out) else { return nil }
        return out
    }

    /// The size the app asked for its Mac window's content in points: of a new window, or the
    /// smallest one. Nil when it asked for none.
    func windowSize(smallest: Bool) -> CGSize? {
        var out = FramebindRect()
        guard framebind_host_window_size(handle, smallest, &out) else { return nil }
        return CGSize(width: CGFloat(out.w), height: CGFloat(out.h))
    }

    /// The UTF-16 offset nearest to a point.
    func imeOffset(xPixels: Float, yPixels: Float) -> Int? {
        let offset = framebind_host_ime_offset_at(handle, xPixels, yPixels)
        return offset >= 0 ? Int(offset) : nil
    }

    /// Connects the app's accessibility elements to the view that draws them. Rust retains neither
    /// `view` nor `context`: keep both until `destroy()` has returned.
    func attachAccessibility(
        view: AnyObject, hook: framebind_accessibility_hook_fn, context: AnyObject
    ) -> Bool {
        let address = Unmanaged.passUnretained(view).toOpaque()
        let attached = framebind_host_accessibility_attach(
            handle, address, hook, Unmanaged.passUnretained(context).toOpaque())
        if attached { accessibilityView = address }
        return attached
    }

    /// Whether VoiceOver or Switch Control runs now.
    func accessibilityAppear(running: Bool) {
        framebind_host_accessibility_appear(handle, running)
    }

    /// The view's accessibility elements. Rust's array is autoreleased, so it is taken unretained.
    func accessibilityElements() -> [Any]? {
        guard let array = framebind_host_accessibility_elements(handle) else { return nil }
        return Unmanaged<NSArray>.fromOpaque(array).takeUnretainedValue() as [AnyObject]
    }

    /// The element at a point in the view's points, from its top left. Nil for the view itself,
    /// which Rust answers when the whole page is one element.
    func accessibilityHitTest(x: Double, y: Double) -> Any? {
        guard let element = framebind_host_accessibility_hit_test(handle, x, y),
            element != accessibilityView
        else { return nil }
        return Unmanaged<AnyObject>.fromOpaque(element).takeUnretainedValue()
    }

    /// The element with the app's focus. Nil when nothing has it, and until something asked for the
    /// elements.
    func accessibilityFocused() -> Any? {
        guard let element = framebind_host_accessibility_focused(handle), element != accessibilityView
        else { return nil }
        return Unmanaged<AnyObject>.fromOpaque(element).takeUnretainedValue()
    }

    /// Runs the actions the accessibility elements queued and posts the notifications.
    func flushAccessibility() -> Bool {
        framebind_host_accessibility_flush(handle)
    }

    /// Ends every gesture without a tap or a fling.
    @discardableResult
    func cancelTouches(timeNanoseconds: Int64) -> Bool {
        framebind_host_cancel_touches(handle, timeNanoseconds)
    }

    /// When the app next needs a frame for a timer or an animation, nil for never.
    var nextDeadlineNanoseconds: Int64? {
        let deadline = framebind_host_next_deadline_ns(handle)
        return deadline >= 0 ? deadline : nil
    }

    /// From the last frame, or from `config` before the first.
    var pageIsDark: Bool { framebind_host_page_dark(handle) }

    /// Hidden, the app draws nothing and has no deadline.
    func setForeground(_ foreground: Bool) {
        framebind_host_foreground(handle, foreground)
    }

    /// An iPhone's move to the background: draws a frame without secrets and lets go of the layer.
    /// False when the cover has to be up until the return, whatever the app chose.
    func enterBackground() -> Bool { framebind_host_enter_background(handle) }

    struct CoverAnswer {
        let isUp: Bool
        /// The renderer stopped: attach the layer again.
        let attachAgain: Bool
        /// The cover is up because the screen is captured.
        let isCaptured: Bool
    }

    /// Tells Rust what the scene did, a `FRAMEBIND_COVER_EVENT_*` code, and asks whether the cover
    /// is up. `always` is false for an app that opted out of the cover.
    func cover(event: Int32, always: Bool) -> CoverAnswer {
        let bits = framebind_host_cover(handle, event, always)
        return CoverAnswer(
            isUp: bits & Int32(FRAMEBIND_COVER_UP) != 0,
            attachAgain: bits & Int32(FRAMEBIND_COVER_ATTACH) != 0,
            isCaptured: bits & Int32(FRAMEBIND_COVER_CAPTURED) != 0)
    }

    /// Ends the host. Release the view that owns the layer after this.
    func destroy() {
        checkTimer?.invalidate()
        checkTimer = nil
        #if FRAMEBIND_LAB
            labTimer?.invalidate()
            labTimer = nil
        #endif
        onWake = nil
        Self.live[handle] = nil
        accessibilityView = nil
        framebind_host_destroy(handle)
        handle = 0
    }

    #if FRAMEBIND_LAB
        /// Logs a line every few seconds and starts the flings of a lab run. Ends by itself when
        /// the app takes no lab value.
        func startLabTimer() {
            guard LabArgument.value != nil, labTimer == nil else { return }
            let timer = Timer(timeInterval: Self.labPeriodSeconds, repeats: true) { [weak self] timer in
                guard let self else {
                    timer.invalidate()
                    return
                }
                let now = Int64(ProcessInfo.processInfo.systemUptime * 1_000_000_000)
                switch framebind_host_lab_tick(handle, now) {
                case Int32(FRAMEBIND_LAB_OFF): timer.invalidate()
                case Int32(FRAMEBIND_LAB_FRAME): onWake?(true)
                default: break
                }
            }
            // `.common`, since a live resize or a drag stops timers of the default mode.
            RunLoop.main.add(timer, forMode: .common)
            labTimer = timer
        }
    #endif

    func failCheck() -> Never {
        exit(1)
    }

    /// Exits 0 when every submitted frame reached the GPU, and 1 when the renderer stopped or the
    /// time is up.
    func startCheckTimer() {
        checkSeconds = 0
        checkTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [unowned self] _ in
            checkSeconds += 1
            let submitted = framebind_host_submitted_frames(handle)
            let presented = framebind_host_presented_frames(handle)
            if presented == UInt64.max { failCheck() }
            if submitted >= 1 && presented >= submitted { exit(0) }
            if checkSeconds >= Self.checkTimeoutSeconds { failCheck() }
        }
    }
}
