#if os(macOS)
import AppKit
import FramebindHostFFI

extension HostView {
    /// The tracking area that reports the pointer over the view while the window is key: moves,
    /// enter and exit, and the cursor updates. `.inVisibleRect` keeps it the size of the view, so
    /// it is made once. A move marks the pointer as inside too, so a window that becomes key under
    /// a pointer that is already inside follows it from the first move, whether or not AppKit
    /// sends an enter then. The window's owner ends the hover when the window stops being key
    /// (`endPointerAndKeys()`), whether or not AppKit sends an exit then.
    func installPointerTracking() {
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseEnteredAndExited, .mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
            owner: self, userInfo: nil)
        addTrackingArea(area)
    }

    /// The primary button: a `FRAMEBIND_POINTER_MOUSE` touch with id 0, from its down to its up,
    /// with the drags between. A Control-click is the Mac's secondary click, sent as one. A click
    /// makes the view the window's first responder again when something else took it, so the keys
    /// come back to the host.
    override func mouseDown(with event: NSEvent) {
        guard !event.modifierFlags.contains(.control) else {
            secondaryClick(event)
            return
        }
        if let window, window.firstResponder !== self { window.makeFirstResponder(self) }
        pointerDown = true
        userAction { sendTouch(event, phase: Int32(FRAMEBIND_TOUCH_BEGAN), first: true) }
    }

    /// The right button, or two fingers on a trackpad.
    override func rightMouseDown(with event: NSEvent) {
        secondaryClick(event)
    }

    /// One secondary click, the whole of it as the button goes down, when AppKit opens its own
    /// context menus; its drags and its way up send nothing. In a window that is not the key one it
    /// makes it so first, since the menu it may open takes the keys' focus.
    private func secondaryClick(_ event: NSEvent) {
        if let window, !window.isKeyWindow {
            NSApplication.shared.activate()
            window.makeKeyAndOrderFront(nil)
        }
        if let window, window.firstResponder !== self { window.makeFirstResponder(self) }
        let (x, y) = pixelPosition(of: event)
        onSecondaryClick?(x, y, Self.eventNanoseconds(event))
    }

    override func mouseDragged(with event: NSEvent) {
        guard pointerDown else {
            super.mouseDragged(with: event)
            return
        }
        sendTouch(event, phase: Int32(FRAMEBIND_TOUCH_MOVED), first: false)
    }

    /// The press ends; the pointer then hovers where it was let go, or has left the view.
    override func mouseUp(with event: NSEvent) {
        guard pointerDown else {
            super.mouseUp(with: event)
            return
        }
        pointerDown = false
        userAction { sendTouch(event, phase: Int32(FRAMEBIND_TOUCH_ENDED), first: false) }
        let point = convert(event.locationInWindow, from: nil)
        pointerInside = bounds.contains(point) && window?.isKeyWindow == true
        if pointerInside {
            sendHover(event)
        } else {
            onHoverEnd?()
            shownCursor = nil
        }
    }

    /// No hover is sent while the button is down: the press's own touches carry the pointer then,
    /// and the hovered element stays as it was until the up.
    override func mouseEntered(with event: NSEvent) {
        pointerInside = true
        guard !pointerDown else { return }
        sendHover(event)
    }

    /// A move also sets the cursor again whenever Rust asks for one that is not the arrow: AppKit
    /// may have put its own cursor back (over the title bar, after a resize) without telling the
    /// view, so the code last set is no proof of what shows.
    override func mouseMoved(with event: NSEvent) {
        pointerInside = true
        guard !pointerDown else { return }
        sendHover(event)
        guard window?.isKeyWindow == true, let code = cursorCode?(),
            code != Int32(FRAMEBIND_CURSOR_DEFAULT)
        else { return }
        shownCursor = code
        Self.cursor(for: code).set()
    }

    override func mouseExited(with event: NSEvent) {
        pointerInside = false
        shownCursor = nil
        guard !pointerDown else { return }
        onHoverEnd?()
    }

    /// AppKit asks for the cursor as the pointer enters the area: the one Rust asks for.
    override func cursorUpdate(with event: NSEvent) {
        let code = cursorCode?() ?? Int32(FRAMEBIND_CURSOR_DEFAULT)
        shownCursor = code
        Self.cursor(for: code).set()
    }

    /// Shows the cursor Rust asks for when it is not the one shown. Called after each call into
    /// the host and after each frame, since a layout change moves what is under a pointer that did
    /// not move. It sets nothing while the pointer is outside the view or the window is not key,
    /// so another app's or view's cursor is left alone.
    func syncCursor() {
        guard pointerInside, window?.isKeyWindow == true, let cursorCode else { return }
        let code = cursorCode()
        guard code != shownCursor else { return }
        shownCursor = code
        Self.cursor(for: code).set()
    }

    /// Ends a press, a trackpad scroll, the hover and the keys held: the window stopped being key
    /// or is hidden, and no up, scroll end, exit or key up may come for them.
    func endPointerAndKeys() {
        if pointerDown {
            pointerDown = false
            onCancelTouches?(FrameDriver.nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0)
        }
        cancelScroll()
        if pointerInside {
            pointerInside = false
            onHoverEnd?()
        }
        shownCursor = nil
        heldKeys.releaseAll()
    }

    private func sendTouch(_ event: NSEvent, phase: Int32, first: Bool) {
        let (x, y) = pixelPosition(of: event)
        onTouch?(
            TouchSample(
                phase: phase, id: 0, kind: Int32(FRAMEBIND_POINTER_MOUSE), xPixels: x, yPixels: y,
                timeNanoseconds: Self.eventNanoseconds(event), first: first))
    }

    private func sendHover(_ event: NSEvent) {
        let (x, y) = pixelPosition(of: event)
        onHover?(x, y, Self.eventNanoseconds(event))
    }

    /// The event's position in physical pixels from the layer's top left: AppKit's view points
    /// have their origin at the bottom left, so y is turned over. The view itself is not flipped,
    /// so nothing changes for its layer.
    func pixelPosition(of event: NSEvent) -> (x: Float, y: Float) {
        let point = convert(event.locationInWindow, from: nil)
        let scale = metalLayer.contentsScale
        return (Float(point.x * scale), Float((bounds.height - point.y) * scale))
    }

    /// The event's time in nanoseconds. `NSEvent.timestamp` counts seconds since the system
    /// started, on the clock the display link's timestamps use, so events and frames share one
    /// clock. A time that does not convert goes as 0, which the host reads as no time.
    static func eventNanoseconds(_ event: NSEvent) -> Int64 {
        FrameDriver.nanoseconds(ofSeconds: event.timestamp) ?? 0
    }

    /// The system cursor for a `FRAMEBIND_CURSOR_*` code; a code the header does not name is the
    /// arrow, as the header says.
    private static func cursor(for code: Int32) -> NSCursor {
        switch code {
        case Int32(FRAMEBIND_CURSOR_TEXT): return .iBeam
        case Int32(FRAMEBIND_CURSOR_POINTER): return .pointingHand
        case Int32(FRAMEBIND_CURSOR_RESIZE_HORIZONTAL):
            if #available(macOS 15, *) { return .columnResize }
            return .resizeLeftRight
        case Int32(FRAMEBIND_CURSOR_RESIZE_VERTICAL):
            if #available(macOS 15, *) { return .rowResize }
            return .resizeUpDown
        case Int32(FRAMEBIND_CURSOR_NOT_ALLOWED): return .operationNotAllowed
        default: return .arrow
        }
    }
}
#endif
