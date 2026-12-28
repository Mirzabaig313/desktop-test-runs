#if os(macOS)
import AppKit
import FramebindHostFFI

/// What one trackpad move sends. Moves are held back until they add up to `beginSlopPoints`, and
/// the begin then carries their sum.
enum ScrollStep {
    case begin(CGPoint)
    case update(CGPoint)
}

/// A trackpad scroll in progress. AppKit gives no velocity with a scroll, so it is worked out from
/// the last moves.
struct ScrollGesture {
    /// The begin decides the axis and whether the scroll is a Back swipe. One AppKit sample can be
    /// a point or less, which is too little for that.
    static let beginSlopPoints: CGFloat = 5
    /// Moves older than this do not count towards the velocity.
    private static let velocityWindowSeconds: TimeInterval = 0.1
    /// Fingers that rested this long before they lifted start no glide.
    private static let restSeconds: TimeInterval = 0.05
    /// Enough for the velocity's window at 120 events a second.
    private static let maxMoves = 16

    private(set) var begun = false
    /// Where the last move was, for a cancel that comes without an event.
    var lastPixels: (x: Float, y: Float) = (0, 0)
    private var held = CGPoint.zero
    private var moves: [(time: TimeInterval, dx: CGFloat, dy: CGFloat)] = []

    init() {
        moves.reserveCapacity(Self.maxMoves)
    }

    mutating func reset() {
        begun = false
        held = .zero
        moves.removeAll(keepingCapacity: true)
    }

    /// Adds one move and says what to send for it.
    mutating func add(time: TimeInterval, delta: CGPoint) -> ScrollStep? {
        if moves.count == Self.maxMoves { moves.removeFirst() }
        moves.append((time, delta.x, delta.y))
        if begun { return .update(delta) }
        held.x += delta.x
        held.y += delta.y
        guard hypot(held.x, held.y) >= Self.beginSlopPoints else { return nil }
        begun = true
        let total = held
        held = .zero
        return .begin(total)
    }

    /// True when a begin was sent, so an end or a cancel is owed.
    mutating func finish() -> Bool {
        defer { reset() }
        return begun
    }

    /// In points per second, zero when the fingers rested. The first move only starts the clock,
    /// since the time before it is not known.
    func velocity(at end: TimeInterval) -> CGPoint {
        guard let last = moves.last, end - last.time <= Self.restSeconds else { return .zero }
        let recent = moves.filter { end - $0.time <= Self.velocityWindowSeconds }
        guard let first = recent.first, recent.count >= 2 else { return .zero }
        let span = last.time - first.time
        guard span > 0 else { return .zero }
        var dx: CGFloat = 0
        var dy: CGFloat = 0
        for move in recent.dropFirst() {
            dx += move.dx
            dy += move.dy
        }
        let velocity = CGPoint(x: dx / span, y: dy / span)
        guard velocity.x.isFinite, velocity.y.isFinite else { return .zero }
        return velocity
    }
}

extension HostView {
    /// AppKit's own scroll views move this far for each line of a wheel that counts in lines.
    private static let pointsPerLine: CGFloat = 10

    /// An event without a phase is a wheel notch, and one with a phase belongs to a trackpad or a
    /// Magic Mouse. Momentum events are dropped, since the host glides by itself.
    ///
    /// The deltas already follow the user's natural scrolling setting, so their signs stay.
    override func scrollWheel(with event: NSEvent) {
        if event.phase.contains(.mayBegin) {
            fingersRested(event)
            return
        }
        guard event.momentumPhase.isEmpty else { return }
        if event.phase.isEmpty {
            wheelStep(event)
        } else {
            trackpadScrolled(event)
        }
    }

    /// The window lost the keys or is hidden, and no end may come for the scroll.
    func cancelScroll() {
        guard scrollGesture.finish() else { return }
        let (x, y) = scrollGesture.lastPixels
        onScroll?(
            ScrollSample(
                phase: ScrollInputPhase.cancel, xPixels: x, yPixels: y, dxPixels: 0, dyPixels: 0,
                vxPixels: 0, vyPixels: 0,
                timeNanoseconds: FrameDriver.nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0))
    }

    /// Fingers that rest on the trackpad stop a glide under the pointer. When they lift without a
    /// move, AppKit sends `.cancelled`, which then has nothing to end.
    private func fingersRested(_ event: NSEvent) {
        cancelScroll()
        sendScroll(ScrollInputPhase.touchDown, event, delta: .zero)
    }

    private func wheelStep(_ event: NSEvent) {
        let perLine = event.hasPreciseScrollingDeltas ? 1 : Self.pointsPerLine
        let delta = CGPoint(x: event.scrollingDeltaX * perLine, y: event.scrollingDeltaY * perLine)
        guard delta != .zero else { return }
        sendScroll(ScrollInputPhase.step, event, delta: delta)
    }

    private func trackpadScrolled(_ event: NSEvent) {
        if event.phase.contains(.began) {
            scrollGesture.reset()
            moveScroll(event)
        } else if event.phase.contains(.changed) {
            moveScroll(event)
        } else if event.phase.contains(.ended) {
            moveScroll(event)
            let velocity = scrollGesture.velocity(at: event.timestamp)
            if scrollGesture.finish() {
                sendScroll(ScrollInputPhase.end, event, delta: .zero, velocity: velocity)
            }
        } else if event.phase.contains(.cancelled) {
            if scrollGesture.finish() {
                sendScroll(ScrollInputPhase.cancel, event, delta: .zero)
            }
        }
    }

    /// The begin does not move the content, so its delta is sent again as the first update.
    private func moveScroll(_ event: NSEvent) {
        let delta = CGPoint(x: event.scrollingDeltaX, y: event.scrollingDeltaY)
        guard delta != .zero else { return }
        switch scrollGesture.add(time: event.timestamp, delta: delta) {
        case .begin(let total):
            sendScroll(ScrollInputPhase.begin, event, delta: total)
            sendScroll(ScrollInputPhase.update, event, delta: total)
        case .update(let move):
            sendScroll(ScrollInputPhase.update, event, delta: move)
        case nil:
            break
        }
    }

    private func sendScroll(_ phase: Int32, _ event: NSEvent, delta: CGPoint, velocity: CGPoint = .zero) {
        let scale = metalLayer.contentsScale
        let (x, y) = pixelPosition(of: event)
        scrollGesture.lastPixels = (x, y)
        onScroll?(
            ScrollSample(
                phase: phase, xPixels: x, yPixels: y,
                dxPixels: Float(delta.x * scale), dyPixels: Float(delta.y * scale),
                vxPixels: Float(velocity.x * scale), vyPixels: Float(velocity.y * scale),
                timeNanoseconds: Self.eventNanoseconds(event)))
    }
}

enum ScrollInputPhase {
    static let step = Int32(FRAMEBIND_SCROLL_STEP)
    static let begin = Int32(FRAMEBIND_SCROLL_BEGIN)
    static let update = Int32(FRAMEBIND_SCROLL_UPDATE)
    static let end = Int32(FRAMEBIND_SCROLL_END)
    static let cancel = Int32(FRAMEBIND_SCROLL_CANCEL)
    static let touchDown = Int32(FRAMEBIND_SCROLL_TOUCH_DOWN)
}
#endif
