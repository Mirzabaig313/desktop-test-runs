import Foundation
import XCTest

@testable import LiveActivityParts

/// How long a test waits for another thread before it calls that a hang.
let hangGuard: TimeInterval = 10

/// What a fake activity does when it is asked to end.
enum EndBehaviour {
    /// It is dismissed, and the call returns.
    case dismissed
    /// It is over, and still on the Lock Screen.
    case ended
    /// The call never returns, and nothing changes.
    case hangs
}

final class FakeActivity: LiveActivity, @unchecked Sendable {
    let id: String
    let slot: Int
    /// Fulfilled by each call of `end`, before it does anything.
    let endAsked = XCTestExpectation(description: "end")
    let updateAsked = XCTestExpectation(description: "update")
    let followed = XCTestExpectation(description: "states followed")

    // Behind `lock`, which makes the class safe to share.
    private let lock = NSLock()
    private var current: LiveActivityState
    private var posts: [LivePost]
    private var ends = 0
    private var told: (@Sendable (LiveActivityState) -> Void)?
    private var behaviour: EndBehaviour
    private var updateGate: Gate?
    private var onNextRead: (@Sendable () -> Void)?

    init(
        _ id: String, slot: Int, state: LiveActivityState = .running, end: EndBehaviour = .dismissed,
        post: LivePost? = nil
    ) {
        self.id = id
        self.slot = slot
        current = state
        behaviour = end
        posts = post.map { [$0] } ?? []
        endAsked.assertForOverFulfill = false
        updateAsked.assertForOverFulfill = false
        followed.assertForOverFulfill = false
    }

    var state: LiveActivityState {
        let (state, work) = lock.withLock {
            defer { onNextRead = nil }
            return (current, onNextRead)
        }
        work?()
        return state
    }
    var endCalls: Int { lock.withLock { ends } }
    /// The titles it was given, in order.
    var titles: [String] { lock.withLock { posts.map(\.state.title) } }

    /// The state changes, and the state stream does not say so.
    func becomes(_ state: LiveActivityState) { lock.withLock { current = state } }

    /// The state stream says `state`; reading the state does not.
    func reports(_ state: LiveActivityState) { lock.withLock { told }?(state) }

    /// Runs `work` in the middle of the next read, which then answers what was true before.
    func duringTheNextRead(_ work: @escaping @Sendable () -> Void) {
        lock.withLock { onNextRead = work }
    }

    func holdUpdates(_ gate: Gate) { lock.withLock { updateGate = gate } }

    func update(_ post: LivePost) async {
        updateAsked.fulfill()
        await lock.withLock { updateGate }?.wait()
        lock.withLock { if current == .running { posts.append(post) } }
    }

    func end() async {
        let behaviour = lock.withLock {
            ends += 1
            return self.behaviour
        }
        switch behaviour {
        case .dismissed: becomes(.dismissed)
        case .ended: lock.withLock { if current == .running { current = .ended } }
        case .hangs: break
        }
        endAsked.fulfill()
        if behaviour == .hangs { await Gate().wait() }
    }

    /// The stream ends at once: what it is told later comes from `reports`.
    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async {
        lock.withLock { self.told = told }
        followed.fulfill()
    }
}

/// Holds whoever waits until it opens.
final class Gate: @unchecked Sendable {
    // Behind `lock`, which makes the class safe to share.
    private let lock = NSLock()
    private var isOpen = false
    private var waiting: [CheckedContinuation<Void, Never>] = []
    private static let hung = Hung()

    func open() {
        let waiting = lock.withLock {
            isOpen = true
            defer { self.waiting = [] }
            return self.waiting
        }
        for continuation in waiting { continuation.resume() }
    }

    func wait() async {
        await withCheckedContinuation { continuation in
            let opens = lock.withLock {
                if !isOpen { waiting.append(continuation) }
                return isOpen
            }
            if opens { continuation.resume() }
            Self.hung.keep(self)
        }
    }

    /// A gate that never opens lives on: a checked continuation that drops prints a warning.
    private final class Hung: @unchecked Sendable {
        private let lock = NSLock()
        private var gates: [Gate] = []
        func keep(_ gate: Gate) { lock.withLock { gates.append(gate) } }
    }
}

struct Refused: Error {}

/// The system, whose clock the test moves. `run` runs its work at once on the caller's thread, but
/// for a `list` or a `request` that a test makes hang, which has a thread of its own.
final class FakeSystem: LiveSystem, @unchecked Sendable {
    // Behind `lock`, which makes the class safe to share.
    private let lock = NSLock()
    private var listed: [FakeActivity] = []
    private var requested: [FakeActivity] = []
    private var now: Duration = .zero
    private var timers: [(at: Duration, work: @Sendable () -> Void)] = []
    private var held: [Int: @Sendable () -> Void] = [:]
    private var holds = 0
    private var releases: [Int] = []
    private var expiresAtOnce = false
    private var listHang: DispatchSemaphore?
    private var refuses = false
    private var onRequest: (@Sendable () -> Void)?
    private var newEnds: EndBehaviour = .dismissed
    private var listsNew = true

    init(_ activities: [FakeActivity] = []) { listed = activities }

    // What a test sets.
    func refuseRequests() { lock.withLock { refuses = true } }
    func beforeRequest(_ work: @escaping @Sendable () -> Void) { lock.withLock { onRequest = work } }
    func newActivities(end: EndBehaviour) { lock.withLock { newEnds = end } }
    /// The system's list never holds an activity that this run started.
    func hideNewActivities() { lock.withLock { listsNew = false } }
    func hangTheList() -> DispatchSemaphore {
        let hang = DispatchSemaphore(value: 0)
        lock.withLock { listHang = hang }
        return hang
    }
    func expireAtOnce() { lock.withLock { expiresAtOnce = true } }

    // What a test reads.
    var started: [FakeActivity] { lock.withLock { requested } }
    /// Every text on a screen.
    var onScreen: [String] {
        let all = lock.withLock { requested }
        return all.filter { $0.state != .dismissed }.compactMap(\.titles.last)
    }
    var holdCount: Int { lock.withLock { holds } }
    var releaseCounts: [Int] { lock.withLock { releases } }

    func advance(_ by: Duration) {
        let end = lock.withLock { now + by }
        while true {
            let next = lock.withLock { () -> (@Sendable () -> Void)? in
                let due = timers.indices.filter { timers[$0].at <= end }
                guard let first = due.min(by: { timers[$0].at < timers[$1].at }) else { return nil }
                now = timers[first].at
                return timers.remove(at: first).work
            }
            guard let next else { break }
            next()
        }
        lock.withLock { now = end }
    }

    /// The system takes the background time back.
    func expireBackgroundTasks() {
        for expiry in lock.withLock({ Array(held.values) }) { expiry() }
    }

    func activities() -> [any LiveActivity] {
        lock.withLock { listHang }?.wait()
        return lock.withLock { listed + (listsNew ? requested : []) }
    }

    func request(_ post: LivePost) throws -> any LiveActivity {
        lock.withLock { onRequest }?()
        return try lock.withLock {
            if refuses { throw Refused() }
            let id = "new \(requested.count)"
            let activity = FakeActivity(id, slot: post.attributes.slot, end: newEnds, post: post)
            requested.append(activity)
            return activity
        }
    }

    func run(_ work: @escaping @Sendable () -> Void) {
        if lock.withLock({ listHang }) == nil {
            work()
        } else {
            Thread.detachNewThread(work)
        }
    }

    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void) {
        lock.withLock { timers.append((now + delay, work)) }
    }

    func beginBackgroundTask(
        onExpiry: @escaping @Sendable () -> Void
    ) -> (@Sendable () -> Void)? {
        let (number, expires) = lock.withLock {
            holds += 1
            releases.append(0)
            held[holds] = onExpiry
            return (holds, expiresAtOnce)
        }
        if expires { onExpiry() }
        return {
            self.lock.withLock {
                self.releases[number - 1] += 1
                self.held[number] = nil
            }
        }
    }
}

/// The answers a call got, in order, and a wait for the first.
final class Answers: @unchecked Sendable {
    let first = XCTestExpectation(description: "an answer")
    // Behind `lock`, which makes the class safe to share.
    private let lock = NSLock()
    private var given: [LiveOutcome] = []

    init() { first.assertForOverFulfill = false }

    var all: [LiveOutcome] { lock.withLock { given } }

    func answer(before: @escaping @Sendable () -> Void = {}) -> LiveAnswer {
        LiveAnswer { outcome in
            before()
            self.lock.withLock { self.given.append(outcome) }
            self.first.fulfill()
        }
    }
}

func post(_ title: String, slot: Int = 0, text: String? = nil) -> LivePost {
    LivePost(
        attributes: LiveAttributes(slot: slot, appName: "Vault"),
        state: LiveAttributes.ContentState(title: title, text: text),
        staleDate: Date(timeIntervalSinceReferenceDate: 0))
}

/// `LiveActivities` over a fake system, with calls that a test waits for.
struct Calls {
    let system: FakeSystem
    let activities: LiveActivities

    init(_ found: [FakeActivity] = []) {
        system = FakeSystem(found)
        activities = LiveActivities(system)
    }

    func show(_ title: String, slot: Int = 0, isFirst: Bool = true) -> Answers {
        let answers = Answers()
        activities.show(isFirst: isFirst, post(title, slot: slot), answers.answer())
        return answers
    }

    func end(_ slots: Set<Int>?) -> Answers {
        let answers = Answers()
        activities.end(slots, answers.answer())
        return answers
    }
}

extension XCTestCase {
    func arrives(
        _ expectations: XCTestExpectation..., file: StaticString = #filePath, line: UInt = #line
    ) {
        let result = XCTWaiter().wait(for: expectations, timeout: hangGuard)
        XCTAssertEqual(result, .completed, "it hangs", file: file, line: line)
    }
}
