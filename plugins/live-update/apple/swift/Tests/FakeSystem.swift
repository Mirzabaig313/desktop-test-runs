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
    /// The call never returns, and nothing changes. It holds no thread.
    case hangs
    /// The call holds its thread until the semaphore is signalled, and nothing changes.
    case blocks(DispatchSemaphore)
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
    private var told: [@Sendable (LiveActivityState) -> Void] = []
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
    func reports(_ state: LiveActivityState) {
        for told in lock.withLock({ told }) { told(state) }
    }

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
        case .hangs, .blocks: break
        }
        endAsked.fulfill()
        switch behaviour {
        case .hangs: await Gate().wait()
        case .blocks(let semaphore): block(on: semaphore)
        case .dismissed, .ended: break
        }
    }

    /// Holds the thread it runs on, as ActivityKit's calls do.
    private func block(on semaphore: DispatchSemaphore) { semaphore.wait() }

    /// The stream stays open until its task is cancelled, as ActivityKit's does. It says nothing by
    /// itself: `reports` does.
    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async {
        lock.withLock { self.told.append(told) }
        followed.fulfill()
        let end = Gate()
        await withTaskCancellationHandler {
            await end.wait()
        } onCancel: {
            end.open()
        }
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

/// The system, whose clock the test moves. `run` runs its work at once on the caller's thread, or on
/// one of its own when a test makes something hang.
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
    private var timeRemaining = Double.greatestFiniteMagnitude
    private var listHang: DispatchSemaphore?
    private var listCalls = 0
    private var emptyReads = 0
    private var usesThreads = false
    /// Work on a thread of its own that has not returned.
    private var openRuns = 0
    private var refusal: (any Error)?
    private var onRequest: (@Sendable () -> Void)?
    private var newEnds: EndBehaviour = .dismissed
    private var listsNew = true

    let maxBlockedCalls: Int

    init(_ activities: [FakeActivity] = [], maxBlockedCalls: Int = 8) {
        listed = activities
        self.maxBlockedCalls = maxBlockedCalls
    }

    // What a test sets.
    func refuseRequests(with error: any Error = Refused()) { lock.withLock { refusal = error } }
    func beforeRequest(_ work: @escaping @Sendable () -> Void) { lock.withLock { onRequest = work } }
    func newActivities(end: EndBehaviour) { lock.withLock { newEnds = end } }
    /// The system's list never holds an activity that this run started.
    func hideNewActivities() { lock.withLock { listsNew = false } }
    /// Each read of the list waits for a signal, on a thread of its own.
    func hangTheList() -> DispatchSemaphore {
        let hang = DispatchSemaphore(value: 0)
        lock.withLock {
            listHang = hang
            usesThreads = true
        }
        return hang
    }
    /// Later reads answer at once again. Those that wait still wait.
    func stopHanging() {
        lock.withLock {
            listHang = nil
            usesThreads = false
        }
    }
    func useThreads() { lock.withLock { usesThreads = true } }
    /// The next `count` reads of the list cannot be made, and do not say so.
    func failReads(_ count: Int) { lock.withLock { emptyReads = count } }
    func list(_ activities: [FakeActivity]) { lock.withLock { listed = activities } }
    func forgetHolds() {
        lock.withLock {
            holds = 0
            releases = []
            held = [:]
        }
    }
    func setTimeRemaining(_ seconds: Double) { lock.withLock { timeRemaining = seconds } }
    func expireAtOnce() { lock.withLock { expiresAtOnce = true } }

    // What a test reads.
    var started: [FakeActivity] { lock.withLock { requested } }
    /// Every text on a screen.
    var onScreen: [String] {
        let all = lock.withLock { requested }
        return all.filter { $0.state != .dismissed }.compactMap(\.titles.last)
    }
    var listCount: Int { lock.withLock { listCalls } }
    var openThreads: Int { lock.withLock { openRuns } }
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
        let hang = lock.withLock {
            listCalls += 1
            return listHang
        }
        hang?.wait()
        return lock.withLock {
            if emptyReads > 0 {
                emptyReads -= 1
                return []
            }
            return listed + (listsNew ? requested : [])
        }
    }

    func request(_ post: LivePost) throws -> any LiveActivity {
        lock.withLock { onRequest }?()
        return try lock.withLock {
            if let refusal { throw refusal }
            let id = "new \(requested.count)"
            let activity = FakeActivity(id, slot: post.attributes.slot, end: newEnds, post: post)
            requested.append(activity)
            return activity
        }
    }

    func run(_ work: @escaping @Sendable () -> Void) {
        let isThreaded = lock.withLock {
            if usesThreads { openRuns += 1 }
            return usesThreads
        }
        guard isThreaded else { return work() }
        Thread.detachNewThread {
            work()
            self.lock.withLock { self.openRuns -= 1 }
        }
    }

    func runAsync(_ work: @escaping @Sendable () async -> Void) {
        Task.detached(operation: work)
    }

    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void) {
        lock.withLock { timers.append((now + delay, work)) }
    }

    var backgroundTimeRemaining: Double { lock.withLock { timeRemaining } }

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
        attributes: FramebindLiveUpdateAttributesV1(slot: slot, appName: "Vault"),
        state: FramebindLiveUpdateAttributesV1.ContentState(title: title, text: text),
        staleDate: Date(timeIntervalSinceReferenceDate: 0))
}

/// `LiveActivities` over a fake system, with calls that a test waits for. It is some seconds into its
/// run, when an empty list is believed at once; `isFresh` is one that has read none.
struct Calls {
    let system: FakeSystem
    let activities: LiveActivities

    init(_ found: [FakeActivity] = [], isFresh: Bool = false, maxBlockedCalls: Int = 8) {
        system = FakeSystem(isFresh ? found : [], maxBlockedCalls: maxBlockedCalls)
        activities = LiveActivities(system)
        if isFresh { return }
        let first = end(nil)
        system.advance(.milliseconds(1_200))
        precondition(first.all == [.done], "the first end of a run")
        system.forgetHolds()
        system.list(found)
    }

    func show(_ title: String, slot: Int = 0, isFirst: Bool = true) -> Answers {
        let answers = Answers()
        activities.show(isFirst: isFirst, post(title, slot: slot), answers.answer())
        return answers
    }

    func end(_ slots: Set<Int>?, holdsApp: Bool = true) -> Answers {
        let answers = Answers()
        activities.end(slots, holdsApp: holdsApp, answers.answer())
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

    /// Lets other threads run until `isTrue`; `hangGuard` only stops a test that hangs.
    func eventually(
        _ isTrue: () -> Bool, file: StaticString = #filePath, line: UInt = #line
    ) {
        let limit = DispatchTime.now() + hangGuard
        while !isTrue() {
            if DispatchTime.now() > limit {
                XCTFail("it hangs", file: file, line: line)
                return
            }
            sched_yield()
        }
    }
}
