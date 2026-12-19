#if os(macOS)
import AppKit
import FramebindHostFFI

/// What one trackpad move sends: nothing while the moves are under the slop, the begin with their
/// total (then one update with the same total) once they reach it, and an update after that.
enum ScrollStep {
    case begin(CGPoint)
    case update(CGPoint)
}

/// Where a trackpad scroll is: whether its begin has been sent (updates and an end follow a begin
/// only, so a scroll that never moved past the slop sends nothing), the moves held back until the
/// slop, the last position sent, and its last moves, from which the release velocity is worked
/// out. AppKit gives a scroll event no velocity, and the momentum events that carry the system's
/// glide are not used.
struct ScrollGesture {
    /// How far, in points, the moves of a scroll add up to before its begin is sent. The begin
    /// picks the axis and whether the scroll is a Back swipe, so it is not decided from one
    /// AppKit sample, which can be a point or less across on a slow vertical scroll.
    static let beginSlopPoints: CGFloat = 5
    /// How far back from the end the moves count towards the velocity.
    private static let velocityWindowSeconds: TimeInterval = 0.1
    /// Fingers that last moved longer ago than this before they lifted were at rest: no glide.
    private static let restSeconds: TimeInterval = 0.05
    /// The most moves kept; at 120 events a second the window holds 12.
    private static let maxMoves = 16

    private(set) var begun = false
    /// The position of the last move sent, in physical pixels, for a cancel that has no event.
    var lastPixels: (x: Float, y: Float) = (0, 0)
    private var held = CGPoint.zero
    private var moves: [(time: TimeInterval, dx: CGFloat, dy: CGFloat)] = []

    init() {
        moves.reserveCapacity(Self.maxMoves)
    }

    /// A new gesture starts: nothing sent, nothing held, no moves.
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

    /// Marks the gesture as ended; true when a begin was sent, so an end or a cancel is owed.
    mutating func finish() -> Bool {
        defer { reset() }
        return begun
    }

    /// The release velocity in points per second at `end`: the moves of the last
    /// `velocityWindowSeconds` over the time they took. The first move of the window counts only
    /// as its start, since the time before it is not known. Zero when the fingers rested before
    /// they lifted, when fewer than two moves fall in the window, and when a component is not
    /// finite.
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
    /// A wheel's line in points, for a wheel whose deltas are lines (`hasPreciseScrollingDeltas`
    /// false): AppKit's own scroll view moves this far per line.
    private static let pointsPerLine: CGFloat = 10

    /// Every scroll event that reaches the view:
    /// - fingers that come to rest on the trackpad (`.mayBegin`) are told as they are, so a glide
    ///   under the pointer stops;
    /// - a momentum event (after the fingers lift) is dropped: the host glides from the end's
    ///   velocity;
    /// - an event with no phase is a wheel notch, one `FRAMEBIND_SCROLL_STEP`;
    /// - an event with a phase is a trackpad's (or a Magic Mouse's) continuous scroll.
    ///
    /// `scrollingDeltaX` and `scrollingDeltaY` are sent as AppKit gives them, in points times the
    /// layer's scale: AppKit has already turned them for the user's natural scrolling setting, so
    /// a positive delta is the content moving right or down, as the header asks, and nothing here
    /// or in the framework turns them again. The host decides whether a trackpad scroll is a
    /// scroll or a Back swipe (`framebind_host_trackpad_back`); this sends the same calls for both.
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

    /// Ends a trackpad scroll in progress with a cancel (the host ends a held scroll with no
    /// velocity, and a Back swipe as cancelled): the window stopped being key or is hidden, and no
    /// end may come for it.
    func cancelScroll() {
        guard scrollGesture.finish() else { return }
        let (x, y) = scrollGesture.lastPixels
        onScroll?(
            ScrollSample(
                phase: ScrollInputPhase.cancel, xPixels: x, yPixels: y, dxPixels: 0, dyPixels: 0,
                vxPixels: 0, vyPixels: 0,
                timeNanoseconds: FrameDriver.nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0))
    }

    /// Fingers rest on the trackpad and have not moved: one `FRAMEBIND_SCROLL_TOUCH_DOWN`, which
    /// starts no scroll. When they lift without moving AppKit sends `.cancelled`, which then has
    /// nothing to cancel. A scroll whose end never came is cancelled first.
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

    /// `.began` starts a gesture and its moves count, `.changed` is a move, `.ended` the last
    /// move and an end with the release velocity, `.cancelled` a cancel (which the host takes as
    /// an end with no velocity, and as a cancelled Back swipe). `.stationary` sends nothing.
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

    /// Sends one move once the slop is reached: the begin with the moves held so far (it picks
    /// the axis and is not applied), then an update with the same total, so nothing is lost; after
    /// the begin, each move as an update.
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

/// The codes of `framebind_host_scroll`'s phase, as Swift values.
enum ScrollInputPhase {
    static let step = Int32(FRAMEBIND_SCROLL_STEP)
    static let begin = Int32(FRAMEBIND_SCROLL_BEGIN)
    static let update = Int32(FRAMEBIND_SCROLL_UPDATE)
    static let end = Int32(FRAMEBIND_SCROLL_END)
    static let cancel = Int32(FRAMEBIND_SCROLL_CANCEL)
    static let touchDown = Int32(FRAMEBIND_SCROLL_TOUCH_DOWN)
}
#endif
