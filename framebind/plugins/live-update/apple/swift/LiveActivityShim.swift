import ActivityKit
import FramebindLiveActivity
import UIKit

// The functions of framebind_live_activity.h, whose comments are their contract. The compiler
// compares each with its declaration there.

/// How Swift writes `framebind_live_completion` for a function that a task may call.
typealias LiveCompletion = @Sendable @convention(c) (UInt64, Int32) -> Void

@c @implementation
public func framebind_live_activity_access() -> Int32 {
    guard #available(iOS 16.2, *), LiveSupport.isBuiltIn else {
        return FRAMEBIND_LIVE_ACCESS_UNSUPPORTED
    }
    return ActivityAuthorizationInfo().areActivitiesEnabled
        ? FRAMEBIND_LIVE_ACCESS_ON : FRAMEBIND_LIVE_ACCESS_OFF
}

@c @implementation
public func framebind_live_activity_show(
    _ slot: UInt32, _ is_first: Bool, _ content: UnsafePointer<FramebindLiveContent>,
    _ call: UInt64, _ completion: @escaping @Sendable @convention(c) (UInt64, Int32) -> Void
) {
    let answer = LiveAnswer(call, completion)
    guard #available(iOS 16.2, *), LiveSupport.isBuiltIn else {
        answer.give(.unavailable)
        return
    }
    let now = Date.now
    let attributes = FramebindLiveUpdateAttributesV1(slot: Int(slot), appName: AppName.shown)
    let post = LivePost(
        attributes: attributes,
        state: FramebindLiveUpdateAttributesV1.ContentState(
            copying: content.pointee, appName: attributes.appName, now: now),
        staleDate: now.addingTimeInterval(TimeInterval(content.pointee.stale_after_ms) / 1_000))
    ActivityKitSystem.activities.show(isFirst: is_first, post, answer)
}

@c @implementation
public func framebind_live_activity_end_slot(
    _ slot: UInt32, _ holds_app: Bool, _ call: UInt64,
    _ completion: @escaping @Sendable @convention(c) (UInt64, Int32) -> Void
) {
    endActivities([Int(slot)], holdsApp: holds_app, LiveAnswer(call, completion))
}

@c @implementation
public func framebind_live_activity_end_every(
    _ holds_app: Bool, _ call: UInt64,
    _ completion: @escaping @Sendable @convention(c) (UInt64, Int32) -> Void
) {
    endActivities(nil, holdsApp: holds_app, LiveAnswer(call, completion))
}

@c @implementation
public func framebind_live_activity_open_settings() {
    Task { @MainActor in
        guard let page = URL(string: UIApplication.openSettingsURLString) else { return }
        _ = await UIApplication.shared.open(page)
    }
}

private func endActivities(_ slots: Set<Int>?, holdsApp: Bool, _ answer: LiveAnswer) {
    // An app that is not built for activities any more can have some of its older version.
    guard #available(iOS 16.2, *) else {
        // There is no activity to end.
        answer.give(.done)
        return
    }
    ActivityKitSystem.activities.end(slots, holdsApp: holdsApp, answer)
}

extension LiveAnswer {
    /// The answer that `completion` gets, with `call`.
    fileprivate convenience init(_ call: UInt64, _ completion: @escaping LiveCompletion) {
        self.init { outcome in
            switch outcome {
            case .failed: completion(call, FRAMEBIND_LIVE_ANSWER_FAILED)
            case .done: completion(call, FRAMEBIND_LIVE_ANSWER_DONE)
            case .removed: completion(call, FRAMEBIND_LIVE_ANSWER_REMOVED)
            case .unavailable: completion(call, FRAMEBIND_LIVE_ANSWER_UNAVAILABLE)
            case .outOfTime: completion(call, FRAMEBIND_LIVE_ANSWER_OUT_OF_TIME)
            }
        }
    }
}

/// The app's name as the home screen shows it.
private enum AppName {
    static let shown: String = {
        for key in ["CFBundleDisplayName", "CFBundleName"] {
            let name = Bundle.main.object(forInfoDictionaryKey: key) as? String
            if let name, !name.isEmpty { return name }
        }
        return ProcessInfo.processInfo.processName
    }()
}

/// ActivityKit and UIKit, as `LiveActivities` uses them.
@available(iOS 16.2, *)
private struct ActivityKitSystem: LiveSystem {
    static let activities = LiveActivities(ActivityKitSystem())

    /// For calls that may hang. Each has a thread of its own; `LiveActivities`' limits and the one
    /// show at a time bound them.
    private static let calls = DispatchQueue(
        label: "dev.framebind.live-update.calls", qos: .userInitiated, attributes: .concurrent)
    /// ActivityKit's `end` and `update` are async, and can block their thread all the same.
    @available(iOS 18.0, *)
    private static let executor = LiveExecutor(calls)
    /// The end's limits run out here, where no call into ActivityKit can hold them up.
    private static let timer = DispatchQueue(
        label: "dev.framebind.live-update.timer", qos: .userInitiated)

    func activities() -> [any LiveActivity] {
        Activity<FramebindLiveUpdateAttributesV1>.activities.map(SystemActivity.init)
    }

    func request(_ post: LivePost) throws -> any LiveActivity {
        do {
            return SystemActivity(
                try Activity.request(
                    attributes: post.attributes, content: post.content, pushType: nil))
        } catch let error as ActivityAuthorizationError where error.lasts {
            throw LiveUnavailable()
        }
    }

    func run(_ work: @escaping @Sendable () -> Void) {
        Self.calls.async(execute: work)
    }

    func runAsync(_ work: @escaping @Sendable () async -> Void) {
        if #available(iOS 18.0, *) {
            Task.detached(
                executorPreference: Self.executor, priority: .userInitiated, operation: work)
        } else {
            Task.detached(priority: .userInitiated, operation: work)
        }
    }

    /// Before iOS 18 an async function of ActivityKit's runs on Swift's shared threads, one for each
    /// core, wherever it is called from. One is left for a show and one for the app.
    var maxBlockedCalls: Int {
        if #available(iOS 18.0, *) { return LiveActivities.maxOpenEndCalls }
        return max(1, ProcessInfo.processInfo.activeProcessorCount - 2)
    }

    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void) {
        let (seconds, attoseconds) = delay.components
        let nanoseconds = Int(seconds) * 1_000_000_000 + Int(attoseconds / 1_000_000_000)
        Self.timer.asyncAfter(deadline: .now() + .nanoseconds(nanoseconds), execute: work)
    }

    /// Any thread may read it (UIApplication.h: NS_SWIFT_NONISOLATED).
    var backgroundTimeRemaining: Double { application?.backgroundTimeRemaining ?? 0 }

    /// Swift gives out `shared` on the main actor only, and this may not wait for the main thread,
    /// so it is read as Objective-C reads it.
    private var application: UIApplication? {
        let shared = UIApplication.perform(#selector(getter: UIApplication.shared))
        return shared?.takeUnretainedValue() as? UIApplication
    }

    func beginBackgroundTask(
        onExpiry: @escaping @Sendable () -> Void
    ) -> (@Sendable () -> Void)? {
        // UIKit lets any thread begin and end a background task (UIApplication.h:
        // NS_SWIFT_NONISOLATED).
        guard let application else { return nil }
        let task = application.beginBackgroundTask(
            withName: "dev.framebind.live-update.end", expirationHandler: onExpiry)
        guard task != .invalid else { return nil }
        return { application.endBackgroundTask(task) }
    }
}

@available(iOS 16.2, *)
extension ActivityAuthorizationError {
    /// A later try would be refused too: the phone has no Live Activities, the app lacks what it
    /// needs for one, or the user turned them off since `areActivitiesEnabled` was read. The others
    /// are about this one try: too many activities, an app that is not in front, too much content.
    fileprivate var lasts: Bool {
        switch self {
        case .unsupported, .unsupportedTarget, .unentitled, .denied: true
        default: false
        }
    }
}

@available(iOS 16.2, *)
extension LivePost {
    fileprivate var content: ActivityContent<FramebindLiveUpdateAttributesV1.ContentState> {
        ActivityContent(state: state, staleDate: staleDate)
    }
}

/// `@unchecked`: ActivityKit does not mark `Activity` as Sendable, and its page names no thread. This
/// type changes nothing in it. It reads properties that have no setter, and calls `update` and `end`,
/// which are bound to no actor.
/// Keeping the id alone and looking the activity up again would need no `@unchecked`, but an activity
/// that just started may not be in the system's list, and an end would then miss it.
@available(iOS 16.2, *)
private struct SystemActivity: LiveActivity, @unchecked Sendable {
    private let activity: Activity<FramebindLiveUpdateAttributesV1>

    init(_ activity: Activity<FramebindLiveUpdateAttributesV1>) {
        self.activity = activity
    }

    var id: String { activity.id }
    var slot: Int { activity.attributes.slot }
    var state: LiveActivityState { LiveActivityState(activity.activityState) }

    func update(_ post: LivePost) async {
        await activity.update(post.content)
    }

    func end() async {
        await activity.end(nil, dismissalPolicy: .immediate)
    }

    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async {
        for await state in activity.activityStateUpdates { told(LiveActivityState(state)) }
    }
}

@available(iOS 16.2, *)
extension LiveActivityState {
    fileprivate init(_ state: ActivityState) {
        switch state {
        case .dismissed: self = .dismissed
        case .ended: self = .ended
        case .active, .stale, .pending: self = .running
        // Not proven gone, so an end does not count it as gone.
        @unknown default: self = .running
        }
    }
}
