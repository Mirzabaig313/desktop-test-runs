#if os(iOS)
import Foundation
import QuartzCore

/// Asks the host for frames and nothing else: one `CADisplayLink` that runs only while the app
/// wants a frame, and one timer for the next deadline while it does not. At rest the link is
/// paused and no timer is armed, so nothing wakes the process.
///
/// `scheduleFrame(wanted)` runs after every call into the host. A wanted frame unpauses the link
/// and cancels the timer. A frame that wants nothing pauses the link, and then, when the app has
/// a deadline (a stepped animation's next step, a timer), one timer fires then and unpauses the
/// link. A wake the cap cut short, or one that comes before the deadline, draws nothing and asks
/// again. A touch that wants nothing does not pause a running link (see `scheduleFrame`).
///
/// Every method runs on the main thread. The owner calls `stop()` before it ends the session.
/// There is no `deinit` that invalidates the link: the link holds a weak proxy, so a driver the
/// owner drops without `stop()` is released and its link keeps firing into nothing.
final class FrameDriver {
    /// The longest a deadline timer waits; a wake at the cap asks the host again.
    private static let longestWaitMilliseconds: Int64 = 60_000
    private static let nanosecondsPerMillisecond: Int64 = 1_000_000

    /// Called after every frame, so the owner can follow what the frame changed: the page's
    /// colour, whether Back is possible (a tap's frame may push a page) and the platform requests
    /// the frame queued (a field focused by it). Returns true when what it did wants a frame.
    var onFrame: (() -> Bool)?

    private let session: HostSession
    private var link: CADisplayLink?
    private var timer: DispatchSourceTimer?
    private var lastFrameNanoseconds: Int64 = 0

    init(session: HostSession) {
        self.session = session
        let link = CADisplayLink(target: LinkTarget(self), selector: #selector(LinkTarget.tick(_:)))
        link.isPaused = true
        // Without a range the system runs the link at 60 Hz on a 120 Hz iPhone (measured on an
        // iPhone 16 Pro), also with `CADisableMinimumFrameDurationOnPhone` in the Info.plist,
        // which this range needs. A 60 Hz display keeps its rate.
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
        // `.common`, so frames keep coming while a touch or a live window resize is tracked.
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    /// Chooses what wakes the app next, from what the last call into the host returned.
    ///
    /// Only a frame's own answer pauses the link (`drawFrame`). A touch or a cancel that wants
    /// nothing leaves a running link running: the frame still owed may be for a reason such a
    /// call does not report (fonts still owed, a colour change, plugin work), and the next tick
    /// decides.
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

    /// Ends the frames that are owed and the timer, for an app that is hidden and draws nothing.
    func pause() {
        cancelTimer()
        link?.isPaused = true
    }

    /// Draws one frame now, for a change the link did not announce (the layer's first show and
    /// each resize), and schedules what follows.
    func drawNow() {
        drawFrame(at: Self.currentNanoseconds())
    }

    /// Ends the link and the timer. No frame is drawn after this.
    func stop() {
        cancelTimer()
        link?.invalidate()
        link = nil
        onFrame = nil
    }

    fileprivate func tick(_ link: CADisplayLink) {
        guard let now = HostView.nanoseconds(ofSeconds: link.timestamp) else { return }
        drawFrame(at: now)
    }

    private func drawFrame(at nanoseconds: Int64) {
        // Times only move forward: a manual frame and the link's clock may differ by a little.
        lastFrameNanoseconds = max(lastFrameNanoseconds, nanoseconds)
        let wanted = session.frame(nowNanoseconds: lastFrameNanoseconds)
        let followUp = onFrame?() ?? false
        // A frame's answer is the whole answer: pause first, and a wanted frame unpauses.
        link?.isPaused = true
        scheduleFrame(wanted || followUp)
    }

    private func armTimer() {
        cancelTimer()
        guard let deadline = session.nextDeadlineNanoseconds else { return }
        let wait = max(deadline - Self.currentNanoseconds(), 0)
        // Rounded up to whole milliseconds, so the wake is never before the deadline.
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

    private static func currentNanoseconds() -> Int64 {
        HostView.nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0
    }
}

/// What the display link holds: it retains its target, so the driver is reached through a weak
/// reference and can be released.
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
