#if os(macOS)
import Foundation
import QuartzCore

/// Draws frames while the app wants them: a display link runs until a frame wants no other, and
/// then one timer waits for the app's next deadline, unless the link's next tick is the frame for
/// it. At rest nothing wakes the process.
///
/// Call `stop()` before the session ends. A driver released without it leaves a display link that
/// fires into nothing.
final class FrameDriver {
    /// The driver asks the host again after this time.
    private static let longestWaitMilliseconds: Int64 = 60_000
    private static let nanosecondsPerMillisecond: Int64 = 1_000_000

    /// Runs after every frame. True when another frame is wanted.
    var onFrame: (() -> Bool)?

    private let session: HostSession
    private var link: CADisplayLink?
    private var timer: DispatchSourceTimer?
    private var lastFrameNanoseconds: Int64 = 0

    init(session: HostSession, view: HostView) {
        self.session = session
        let link = view.displayLink(target: LinkTarget(self), selector: #selector(LinkTarget.tick(_:)))
        link.isPaused = true
        // `.common`, so that frames keep coming during a live resize.
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    /// Starts the link when a frame is wanted. Otherwise a running link keeps running until its
    /// next frame, since a frame can be owed for a reason that this call does not know of.
    func scheduleFrame(_ wanted: Bool) {
        guard let link else { return }
        if wanted {
            cancelTimer()
            link.isPaused = false
            return
        }
        guard link.isPaused else { return }
        armTimer()
    }

    /// Stops the frames and the timer of a hidden app.
    func pause() {
        cancelTimer()
        link?.isPaused = true
    }

    /// Draws one frame now, for the first show and for a resize.
    func drawNow() {
        drawFrame(at: Self.currentNanoseconds())
    }

    /// Ends the link and the timer for good.
    func stop() {
        cancelTimer()
        link?.invalidate()
        link = nil
        onFrame = nil
    }

    fileprivate func tick(_ link: CADisplayLink) {
        guard let now = Self.nanoseconds(ofSeconds: link.timestamp) else { return }
        drawFrame(at: now, nextTick: Self.nanoseconds(ofSeconds: link.targetTimestamp))
    }

    /// `nextTick` is when a running link fires next, nil outside its tick.
    private func drawFrame(at nanoseconds: Int64, nextTick: Int64? = nil) {
        // `drawNow` and the link's clock can differ a little, and time never goes back.
        lastFrameNanoseconds = max(lastFrameNanoseconds, nanoseconds)
        let wanted = session.frame(nowNanoseconds: lastFrameNanoseconds)
        let followUp = onFrame?() ?? false
        // Only a frame's own answer pauses the link.
        link?.isPaused = true
        scheduleFrame(wanted || followUp || isDue(by: nextTick))
    }

    /// Whether the app's next deadline comes no later than the link's next tick. The timer can fire
    /// 2 ms late, after that tick, and the app would get its frame one refresh later.
    private func isDue(by nextTick: Int64?) -> Bool {
        guard let nextTick, let deadline = session.nextDeadlineNanoseconds else { return false }
        return deadline <= nextTick
    }

    private func armTimer() {
        cancelTimer()
        guard let deadline = session.nextDeadlineNanoseconds else { return }
        let wait = max(deadline - Self.currentNanoseconds(), 0)
        // Rounded up, so the timer never fires before the deadline.
        let milliseconds = min(
            (wait + Self.nanosecondsPerMillisecond - 1) / Self.nanosecondsPerMillisecond,
            Self.longestWaitMilliseconds)
        let source = DispatchSource.makeTimerSource(queue: .main)
        source.schedule(deadline: .now() + .milliseconds(Int(milliseconds)), leeway: .milliseconds(1))
        source.setEventHandler { [weak self] in
            self?.cancelTimer()
            self?.link?.isPaused = false
        }
        timer = source
        source.resume()
    }

    private func cancelTimer() {
        timer?.cancel()
        timer = nil
    }

    /// Nil for a time the host does not take.
    static func nanoseconds(ofSeconds seconds: TimeInterval) -> Int64? {
        let value = seconds * 1_000_000_000
        guard value.isFinite, value >= 0, value < Double(Int64.max) else { return nil }
        return Int64(value)
    }

    private static func currentNanoseconds() -> Int64 {
        nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0
    }
}

/// A display link retains its target. This one holds the driver weakly.
private final class LinkTarget: NSObject {
    private weak var driver: FrameDriver?

    init(_ driver: FrameDriver) {
        self.driver = driver
    }

    @objc func tick(_ link: CADisplayLink) {
        driver?.tick(link)
    }
}
#endif
