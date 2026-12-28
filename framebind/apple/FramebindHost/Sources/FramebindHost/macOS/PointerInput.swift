#if os(macOS)
import AppKit
import FramebindHostFFI

extension HostView {
    /// Reports the pointer while the window is key. `.inVisibleRect` keeps the area as large as the
    /// view.
    func installPointerTracking() {
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseEnteredAndExited, .mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
            owner: self, userInfo: nil)
        addTrackingArea(area)
    }

    /// A press of the primary button is a touch with id 0. A Control-click is a secondary click.
    override func mouseDown(with event: NSEvent) {
        guard !event.modifierFlags.contains(.control) else {
            secondaryClick(event)
            return
        }
        if let window, window.firstResponder !== self { window.makeFirstResponder(self) }
        pointerDown = true
        userAction { sendTouch(event, phase: Int32(FRAMEBIND_TOUCH_BEGAN), first: true) }
    }

    override func rightMouseDown(with event: NSEvent) {
        secondaryClick(event)
    }

    /// Sent once, as the button goes down, like AppKit's own context menus. The menu it opens needs
    /// the keys, so the window becomes key first.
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

    /// After the press the pointer hovers again, or it has left the view.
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

    /// While the button is down, the press's touches carry the pointer.
    override func mouseEntered(with event: NSEvent) {
        pointerInside = true
        guard !pointerDown else { return }
        sendHover(event)
    }

    /// Sets the cursor again on each move, since AppKit can change it without telling the view,
    /// over the title bar for example.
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

    override func cursorUpdate(with event: NSEvent) {
        let code = cursorCode?() ?? Int32(FRAMEBIND_CURSOR_DEFAULT)
        shownCursor = code
        Self.cursor(for: code).set()
    }

    /// Follows the cursor Rust asks for, which can change under a pointer that rests. It leaves the
    /// cursor alone while the pointer is outside the view or the window is not key.
    func syncCursor() {
        guard pointerInside, window?.isKeyWindow == true, let cursorCode else { return }
        let code = cursorCode()
        guard code != shownCursor else { return }
        shownCursor = code
        Self.cursor(for: code).set()
    }

    /// Ends the press, the scroll, the hover and the held keys: the window lost the keys or is
    /// hidden, and no up may come for them.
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

    /// Physical pixels from the layer's top left. AppKit counts from the bottom left.
    func pixelPosition(of event: NSEvent) -> (x: Float, y: Float) {
        let point = convert(event.locationInWindow, from: nil)
        let scale = metalLayer.contentsScale
        return (Float(point.x * scale), Float((bounds.height - point.y) * scale))
    }

    /// `NSEvent.timestamp` is on the display link's clock. The host reads 0 as no time.
    static func eventNanoseconds(_ event: NSEvent) -> Int64 {
        FrameDriver.nanoseconds(ofSeconds: event.timestamp) ?? 0
    }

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
