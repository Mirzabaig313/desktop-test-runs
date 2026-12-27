import FramebindHostFFI
import Foundation

/// One touch sample as `framebind_host_touch` takes it, positions in physical pixels and the
/// time in nanoseconds on the clock the frames use.
struct TouchSample {
    let phase: Int32
    let id: Int32
    let kind: Int32
    let xPixels: Float
    let yPixels: Float
    let timeNanoseconds: Int64
    let first: Bool
}

/// One wheel step or one phase of a trackpad scroll as `framebind_host_scroll` takes it:
/// positions and deltas in physical pixels, the way the content moves (what UIKit reports, not
/// inverted), the release velocity in physical pixels per second for an end, and the time in
/// nanoseconds on the clock the frames use.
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

/// One hardware key press as `framebind_host_key` takes it: the code, the character, the
/// modifier bits, and whether it is a repeat of a key already held (the UIKit shell sends false,
/// since UIKit sends `pressesBegan` once for a held key; the AppKit shell sends `isARepeat`).
/// `soft` is for keys the text system makes
/// (a soft Backspace); a hardware press is never soft.
struct KeySample {
    let key: Int32
    let character: UInt32
    let modifiers: Int32
    let isRepeat: Bool
    let soft: Bool
}

/// One platform request as `framebind_host_take_request` hands it over. `numbers` are the
/// selection's start and end and the composing range's start and end for the input kinds (the
/// composing range is -1 and -1 without one); for a copy, 1 when sensitive and the serial.
struct HostRequest {
    let kind: Int32
    let flags: UInt32
    let numbers: (Int64, Int64, Int64, Int64)
    let textUnits: Int

    /// Whether the editor's traits differ from the last ones a start or restart carried.
    var traitsChanged: Bool { flags & UInt32(FRAMEBIND_REQUEST_TRAITS_CHANGED) != 0 }

    /// A COPY's: whether its text is sensitive (a revealed secret's).
    var isSensitive: Bool { numbers.0 == 1 }

    /// A COPY's or a CLEAR_CLIPBOARD's serial.
    var serial: Int64 { numbers.1 }
}

/// What the focused field asks of the keyboard and where its selection is, as
/// `framebind_host_editor_info` answers. Offsets are UTF-16 units.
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

    /// The composing range, nil without one.
    var composing: (start: Int, end: Int)? {
        composingStart >= 0 && composingEnd >= composingStart ? (composingStart, composingEnd) : nil
    }

    func has(_ flag: Int32) -> Bool { flags & UInt32(flag) != 0 }
}

/// Owns one `framebind_host_t`: starts the host, wraps the calls into Rust and ends it. Every
/// method runs on the main thread. It imports no UIKit or AppKit, so a macOS shell can use it.
///
/// The owner calls `destroy()` before it releases the view that owns the layer; there is no
/// `deinit` that does it.
///
/// A session whose Rust library has another ABI version, or whose host did not start, has no
/// host: every call is then refused and `hasHost` is false.
final class HostSession {
    /// The argument that turns on the build script's check run.
    static let checkArgument = "--check"
    static let isCheckRun = CommandLine.arguments.contains(checkArgument)

    /// A check run that has not ended after this long exits 1 (the script's own limit is longer).
    private static let checkTimeoutSeconds = 10.0
    private static let longestLocaleBytes = 64
    #if FRAMEBIND_LAB
        /// The time between two lab lines, and between two flings of a run that makes them: the pace
        /// of `scripts/compare.sh`'s flings on Android.
        private static let labPeriodSeconds = 4.0
    #endif

    private var handle: framebind_host_t = 0
    private var checkTimer: Timer?
    #if FRAMEBIND_LAB
        private var labTimer: Timer?
    #endif
    /// The view given to `attachAccessibility`, as the address Rust hands back for "the view
    /// itself". It is compared, never read.
    private var accessibilityView: UnsafeMutableRawPointer?
    private var checkSeconds = 0.0

    var hasHost: Bool { handle != 0 }

    /// What the owner does after a delivery the wake hook posted: the argument is
    /// `framebind_host_deliver`'s answer, true when a frame is wanted. `HostSceneDelegate` (UIKit)
    /// and `HostApp` (AppKit) set it to their after-call step; while it is nil the delivery still
    /// runs and the answer is dropped, so what it changed waits for the next frame or input.
    var onWake: ((Bool) -> Void)?

    /// A live session, held weakly: the registry never keeps a session alive.
    private final class Entry {
        weak var session: HostSession?
        init(_ session: HostSession) { self.session = session }
    }

    /// The live sessions by handle. Main thread only: filled at create, emptied at `destroy()`.
    private static var live: [framebind_host_t: Entry] = [:]

    /// The live session `handle` names, nil for one that ended.
    static func session(for handle: framebind_host_t) -> HostSession? {
        live[handle]?.session
    }

    /// The wake hook Rust calls from any thread: it captures nothing and only posts one delivery
    /// to the main queue. The block looks the handle up there, so a wake that comes after
    /// `destroy()` finds no session, and Rust refuses the ended handle too.
    static let wakeHook: framebind_wake_fn = { handle in
        DispatchQueue.main.async { HostSession.session(for: handle)?.deliverFromWake() }
    }

    init() {
        guard framebind_host_abi_version() == UInt32(FRAMEBIND_HOST_ABI_VERSION) else { return }
        handle = Self.createHost()
        guard handle != 0 else { return }
        _ = framebind_host_set_device(handle, Self.device)
        // Registered before the hook is set: setting it may call it at once for a value the
        // app's build sent, and the block it posts looks the session up.
        Self.live[handle] = Entry(self)
        _ = framebind_host_set_wake(handle, Self.wakeHook)
    }

    /// The delivery a wake posted: runs what waits for the main thread, then hands the owner
    /// whether a frame is wanted.
    private func deliverFromWake() {
        let wanted = framebind_host_deliver(handle)
        onWake?(wanted)
    }

    /// What this process runs on, for `framebind_host_set_device`: an iPhone or iPad running its
    /// own build, or anything else. An iPhone build also runs on an Apple-silicon Mac ("Designed
    /// for iPhone", PlayCover), where `isiOSAppOnMac` is true and the pasteboard is the Mac's, and
    /// on visionOS, where `isiOSAppOnVision` is true (iOS 26.1 and later; before that the flag does
    /// not exist and the answer is the iPhone's). The simulator is never an iPhone.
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
        // The entries borrow these buffers for the call only; they are freed when it returns.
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

    /// Starts drawing into `layer`, a `CAMetalLayer`, at the given size in physical pixels.
    /// Rust retains the layer until `enterBackground` or `destroy`.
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

    /// How close together the app sets its controls (`framebind_host_set_density`): a
    /// `FRAMEBIND_DENSITY_*` code. True when it changed, and the app then wants a frame.
    @discardableResult
    func setDensity(code: Int32) -> Bool {
        framebind_host_set_density(handle, code)
    }

    /// The display settings the system holds (`framebind_host_set_display`): the OR of the
    /// `FRAMEBIND_DISPLAY_*` bits that are on. True when one changed, and the app then wants a frame.
    @discardableResult
    func setDisplay(flags: UInt32) -> Bool {
        framebind_host_set_display(handle, flags)
    }

    /// Whether the system says that the screen is recorded, mirrored or shared
    /// (`framebind_host_set_captured`). True when it changed: the cover is then asked for again and a
    /// frame drawn at once.
    func setCaptured(_ captured: Bool) -> Bool {
        framebind_host_set_captured(handle, captured)
    }

    /// Whether the window looks like the one the user works in
    /// (`framebind_host_set_window_active`). The host starts with true, and only the native Mac
    /// sends it. True when it changed, and the app then wants a frame.
    @discardableResult
    func setWindowActive(_ active: Bool) -> Bool {
        framebind_host_set_window_active(handle, active)
    }

    /// Whether the window has the keyboard (`framebind_host_set_window_focused`). The host starts
    /// with true, and only the native Mac sends it. True when it changed, and the app then wants a
    /// frame.
    @discardableResult
    func setWindowFocused(_ focused: Bool) -> Bool {
        framebind_host_set_window_focused(handle, focused)
    }

    /// Whether a two-finger horizontal swipe may go back (`framebind_host_trackpad_back`). The host
    /// starts with it off. The Mac Catalyst scene turns it on once, at connect; the native Mac
    /// follows the user's "Swipe between pages" setting; the iPhone never turns it on.
    func setTrackpadBack(_ on: Bool) {
        framebind_host_trackpad_back(handle, on)
    }

    /// The colour of the page for the dark or light theme, as `framebind_host_page_color` packs it:
    /// red in the top byte, alpha in the low one. The shell keeps no colour of its own.
    func pageColor(dark: Bool) -> UInt32 {
        framebind_host_page_color(handle, dark)
    }

    /// The window's safe area in physical pixels. True when it changed, and the app then wants a
    /// frame. The host converts it to points with the scale `config` set, and again when that
    /// scale changes.
    @discardableResult
    func insets(leftPixels: Int32, topPixels: Int32, rightPixels: Int32, bottomPixels: Int32) -> Bool {
        framebind_host_insets(handle, leftPixels, topPixels, rightPixels, bottomPixels)
    }

    /// Draws one frame at `now`. True when the app wants another.
    @discardableResult
    func frame(nowNanoseconds: Int64) -> Bool {
        framebind_host_frame(handle, nowNanoseconds)
    }

    /// One touch sample. True when the app wants a frame.
    @discardableResult
    func touch(_ sample: TouchSample) -> Bool {
        framebind_host_touch(
            handle, sample.phase, sample.id, sample.kind, sample.xPixels, sample.yPixels,
            sample.timeNanoseconds, sample.first)
    }

    /// The pointer is at the given position in physical pixels with no button down
    /// (`framebind_host_hover`). True when the app wants a frame.
    @discardableResult
    func hover(xPixels: Float, yPixels: Float, timeNanoseconds: Int64) -> Bool {
        framebind_host_hover(handle, xPixels, yPixels, timeNanoseconds)
    }

    /// The pointer left the window (`framebind_host_hover_end`). True when the app wants a frame.
    @discardableResult
    func hoverEnd() -> Bool {
        framebind_host_hover_end(handle)
    }

    /// The cursor the element under the pointer asks for, a `FRAMEBIND_CURSOR_*` code.
    var cursor: Int32 { framebind_host_cursor(handle) }

    /// A secondary click at the given position in physical pixels, the whole of it in one call
    /// (`framebind_host_secondary_click`). True when the app wants a frame.
    @discardableResult
    func secondaryClick(xPixels: Float, yPixels: Float, timeNanoseconds: Int64) -> Bool {
        framebind_host_secondary_click(handle, xPixels, yPixels, timeNanoseconds)
    }

    /// The items of a menu bar that do something now, `FRAMEBIND_MENU_ENABLED_*` bits
    /// (`framebind_host_menu_enabled`).
    var menuEnabled: UInt32 { framebind_host_menu_enabled(handle) }

    /// One wheel step or trackpad scroll phase. True when the app wants a frame.
    @discardableResult
    func scroll(_ sample: ScrollSample) -> Bool {
        framebind_host_scroll(
            handle, sample.phase, sample.xPixels, sample.yPixels, sample.dxPixels, sample.dyPixels,
            sample.vxPixels, sample.vyPixels, sample.timeNanoseconds)
    }

    /// One back event (`framebind_host_back`): the kind, the progress and the edge as the header's
    /// codes. True when the app handled it, and then wants a frame.
    @discardableResult
    func back(kind: Int32, fraction: Float, edge: Int32) -> Bool {
        framebind_host_back(handle, kind, fraction, edge)
    }

    /// Whether a back now would be handled by the app. Read after every call into the host.
    var canGoBack: Bool { framebind_host_can_go_back(handle) }

    /// One phase of the left-edge pan, in physical pixels (`framebind_host_back_swipe`). True when
    /// the app handled the event the phase made, and then wants a frame.
    @discardableResult
    func backSwipe(phase: Int32, dxPixels: Float, vxPixelsPerSecond: Float) -> Bool {
        framebind_host_back_swipe(handle, phase, dxPixels, vxPixelsPerSecond)
    }

    /// One hardware key press (`framebind_host_key`): whether the app took it, and whether a frame
    /// is wanted. A press the app did not take answers neither.
    func key(_ sample: KeySample) -> (handled: Bool, frame: Bool) {
        let answer = framebind_host_key(
            handle, sample.key, sample.character, sample.modifiers, sample.isRepeat, sample.soft)
        return (answer & Int32(FRAMEBIND_KEY_HANDLED) != 0, answer & Int32(FRAMEBIND_KEY_FRAME) != 0)
    }

    /// The shell tells Rust whether its text input is held (`framebind_host_text_view`): UIKit's
    /// text input view is first responder, or AppKit's host view holds it for a focused field.
    func textView(held: Bool) {
        framebind_host_text_view(handle, held)
    }

    /// The oldest platform request the host has not handed over, nil when none waits. The shell
    /// calls it after every call into Rust and every frame, until it answers nil.
    func takeRequest() -> HostRequest? {
        var out = FramebindRequest()
        guard framebind_host_take_request(handle, &out) else { return nil }
        return HostRequest(kind: out.kind, flags: out.flags, numbers: out.numbers, textUnits: out.text_units)
    }

    /// Runs `body` with the text of the copy request taken last (`framebind_host_request_text`),
    /// nil when Rust holds none. The buffer holds `units`, the request's `text_units`, and is
    /// zeroed with `memset_s` once `body` returns, on every path: the pasteboard takes the text
    /// first. Call it before the next `takeRequest`, which wipes Rust's copy.
    func withCopyText<T>(units: Int, _ body: (String) -> T) -> T? {
        guard units >= 0 else { return nil }
        var buffer = [UInt16](repeating: 0, count: units)
        defer { buffer.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        let written = buffer.withUnsafeMutableBufferPointer {
            framebind_host_request_text(handle, $0.baseAddress, $0.count)
        }
        guard written >= 0, written <= units else { return nil }
        // Made from the buffer itself, so no copy of the array's storage outlives the zeroing.
        let text = buffer.withUnsafeBufferPointer {
            String(decoding: UnsafeBufferPointer(rebasing: $0[..<Int(written)]), as: UTF16.self)
        }
        return body(text)
    }

    /// The pasteboard took the copy with `serial` (`framebind_host_copied`): a cut's text goes
    /// now. True when a field changed, and the app then wants a frame.
    func copied(serial: Int64) -> Bool {
        framebind_host_copied(handle, serial)
    }

    /// The pasteboard's text, for a paste request (`framebind_host_paste`). True when the focused
    /// field took it, and the app then wants a frame. A text longer than
    /// `FRAMEBIND_MAX_TEXT_UNITS` UTF-16 units is refused here, before an array of it is made;
    /// the array handed to Rust is zeroed with `memset_s` once the call returns.
    func paste(_ text: String) -> Bool {
        guard text.utf16.count <= Int(FRAMEBIND_MAX_TEXT_UNITS) else { return false }
        var units = Array(text.utf16)
        defer { units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        return units.withUnsafeBufferPointer { framebind_host_paste(handle, $0.baseAddress, $0.count) }
    }

    /// What the focused field asks of the keyboard, nil without a focused field.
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

    /// One edit from the text system (`framebind_host_ime_edit`). True when a frame is wanted. The
    /// caller zeroes `units` once this returns.
    @discardableResult
    func imeEdit(op: Int32, units: [UInt16], a: Int64 = 0, b: Int64 = 0) -> Bool {
        units.withUnsafeBufferPointer { framebind_host_ime_edit(handle, op, $0.baseAddress, $0.count, a, b) }
    }

    /// One text in place of the UTF-16 range `start..<end`, or of the composition or the selection
    /// with -1 and -1, and then a part of a composed text selected (`framebind_host_ime_replace`):
    /// one call, so Rust keeps all of it in one field when the app moves the focus in the middle.
    /// True when a frame is wanted. The caller zeroes `units` once this returns.
    func imeReplace(
        op: Int32, units: [UInt16], start: Int = -1, end: Int = -1, selectStart: Int = -1, selectEnd: Int = -1
    ) -> Bool {
        units.withUnsafeBufferPointer {
            framebind_host_ime_replace(
                handle, op, $0.baseAddress, $0.count, Int64(start), Int64(end), Int64(selectStart),
                Int64(selectEnd))
        }
    }

    /// The focused field's text of the UTF-16 range `start..<end` (`framebind_host_ime_text`), nil
    /// when Rust refuses. The buffer holds the range's length up to the cap plus one unit (a
    /// start inside a surrogate pair takes the whole pair), which always holds the answer, and is
    /// zeroed with `memset_s` once the string is made, on every path.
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
        // Made from the buffer itself, so no copy of the array's storage outlives the zeroing.
        return units.withUnsafeBufferPointer {
            String(decoding: UnsafeBufferPointer(rebasing: $0[..<Int(written)]), as: UTF16.self)
        }
    }

    /// Whether the unit at `offset` of the focused field is the first half of a surrogate pair
    /// (`framebind_host_ime_text` of two units: Rust rounds an end inside a pair down, so one unit
    /// would read nothing there). The buffer is zeroed with `memset_s` on every path and no string
    /// is made. False when Rust refuses.
    func startsSurrogatePair(at offset: Int) -> Bool {
        guard offset >= 0, offset < Int.max - 2 else { return false }
        var units = [UInt16](repeating: 0, count: 3)
        defer { units.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) } }
        let written = units.withUnsafeMutableBufferPointer {
            framebind_host_ime_text(handle, Int64(offset), Int64(offset) + 2, $0.baseAddress, $0.count)
        }
        return written >= 1 && UTF16.isLeadSurrogate(units[0])
    }

    /// The box of the UTF-16 range `start..<end` in window pixels (`framebind_host_ime_rect`), or
    /// the caret's box for an empty range; nil when Rust gives none.
    func imeRect(start: Int, end: Int) -> FramebindRect? {
        var out = FramebindRect()
        guard framebind_host_ime_rect(handle, Int64(start), Int64(end), &out) else { return nil }
        return out
    }

    /// The UTF-16 offset nearest to the window point in pixels (`framebind_host_ime_offset_at`),
    /// nil when Rust gives none.
    func imeOffset(xPixels: Float, yPixels: Float) -> Int? {
        let offset = framebind_host_ime_offset_at(handle, xPixels, yPixels)
        return offset >= 0 ? Int(offset) : nil
    }

    /// Connects the app's accessibility tree to the view that draws it
    /// (`framebind_host_accessibility_attach`). Rust keeps both as addresses, so the owner keeps
    /// `view` and `context` until `destroy()` has returned. `hook` is called on the main thread
    /// with `context`, and only posts one after-call step to the main queue. False when Rust
    /// refuses (a second attach, an object that is no `UIView`, on the native Mac no `NSView`).
    func attachAccessibility(
        view: AnyObject, hook: framebind_accessibility_hook_fn, context: AnyObject
    ) -> Bool {
        let address = Unmanaged.passUnretained(view).toOpaque()
        let attached = framebind_host_accessibility_attach(
            handle, address, hook, Unmanaged.passUnretained(context).toOpaque())
        if attached { accessibilityView = address }
        return attached
    }

    /// Whether an assistive technology runs now (`framebind_host_accessibility_appear`). Rust
    /// calls the hook when something follows from it, so no after-call step is needed.
    func accessibilityAppear(running: Bool) {
        framebind_host_accessibility_appear(handle, running)
    }

    /// The view's accessibility elements (`framebind_host_accessibility_elements`), nil when Rust
    /// has none to give now. Rust's array is autoreleased: it is taken unretained.
    func accessibilityElements() -> [Any]? {
        guard let array = framebind_host_accessibility_elements(handle) else { return nil }
        return Unmanaged<NSArray>.fromOpaque(array).takeUnretainedValue() as [AnyObject]
    }

    /// The accessibility element at a point in the view's points
    /// (`framebind_host_accessibility_hit_test`), nil for none and for the view itself, which
    /// is no element (Rust answers it when the whole page is one). It is taken unretained, as the
    /// elements are.
    func accessibilityHitTest(x: Double, y: Double) -> Any? {
        guard let element = framebind_host_accessibility_hit_test(handle, x, y),
            element != accessibilityView
        else { return nil }
        return Unmanaged<AnyObject>.fromOpaque(element).takeUnretainedValue()
    }

    /// The accessibility element the app's focus is on (`framebind_host_accessibility_focused`), nil
    /// for none, for the view itself (the focus is on nothing) and until something asked for the
    /// elements. After a dropped tree the question builds the tree again. Taken unretained, as they
    /// are.
    func accessibilityFocused() -> Any? {
        guard let element = framebind_host_accessibility_focused(handle), element != accessibilityView
        else { return nil }
        return Unmanaged<AnyObject>.fromOpaque(element).takeUnretainedValue()
    }

    /// Runs the actions the accessibility elements queued and posts the notifications
    /// (`framebind_host_accessibility_flush`): the first step after every call into the host and
    /// every frame. True when an action ran, and the app then wants a frame.
    func flushAccessibility() -> Bool {
        framebind_host_accessibility_flush(handle)
    }

    /// Ends every gesture. True when the app wants a frame.
    @discardableResult
    func cancelTouches(timeNanoseconds: Int64) -> Bool {
        framebind_host_cancel_touches(handle, timeNanoseconds)
    }

    /// When the app next needs a frame for a timer or a stepped animation, in nanoseconds on the
    /// clock `frame(nowNanoseconds:)` takes, or nil for none (at rest, with no layer, hidden).
    var nextDeadlineNanoseconds: Int64? {
        let deadline = framebind_host_next_deadline_ns(handle)
        return deadline >= 0 ? deadline : nil
    }

    /// Whether the page is dark: the last frame's background, or the system setting before one.
    var pageIsDark: Bool { framebind_host_page_dark(handle) }

    /// The app is shown or hidden. Hidden, it draws nothing and has no deadline.
    func setForeground(_ foreground: Bool) {
        framebind_host_foreground(handle, foreground)
    }

    /// The app enters the background on an iPhone: the masked frame, the clears, then the layer is let
    /// go (`framebind_host_enter_background`). False when the page showed a secret as it left or just
    /// before, or the masked frame was not completed: the cover is then up whatever the app chose.
    func enterBackground() -> Bool { framebind_host_enter_background(handle) }

    /// What Rust answers for the privacy cover (`framebind_host_cover`).
    struct CoverAnswer {
        /// The cover is up.
        let isUp: Bool
        /// The renderer stopped, or did not start: attach the layer again.
        let attachAgain: Bool
        /// The screen is captured and the app hides all of itself then.
        let isCaptured: Bool
    }

    /// Tells Rust what the scene did, a `FRAMEBIND_COVER_EVENT_*` code. `always` is false for an app
    /// that opted out of the cover.
    func cover(event: Int32, always: Bool) -> CoverAnswer {
        let bits = framebind_host_cover(handle, event, always)
        return CoverAnswer(
            isUp: bits & Int32(FRAMEBIND_COVER_UP) != 0,
            attachAgain: bits & Int32(FRAMEBIND_COVER_ATTACH) != 0,
            isCaptured: bits & Int32(FRAMEBIND_COVER_CAPTURED) != 0)
    }

    /// Ends the host. The view that owns the layer is released after this returns.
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

    // MARK: the lab run

    #if FRAMEBIND_LAB
        /// Starts the lab timer of a process launched with `--lab`: each tick asks Rust for the lab
        /// line and the next fling (`framebind_host_lab_tick`), and a wanted frame goes the way a
        /// wake's does. The first answer of a host with no lab run (the app takes no lab start, or the
        /// value was refused) ends the timer. A process without the argument starts none.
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
            // `.common`, so the lines keep their pace while a window is resized or a page dragged.
            RunLoop.main.add(timer, forMode: .common)
            labTimer = timer
        }
    #endif

    // MARK: the check run

    /// Ends a check run with 1.
    func failCheck() -> Never {
        exit(1)
    }

    /// Starts the check timer: once a second it reads the frame counts. It is a check aid and
    /// draws nothing. The process exits 0 when a frame was submitted and every submitted frame
    /// has been presented, and 1 when the renderer stopped or the time is up.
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
