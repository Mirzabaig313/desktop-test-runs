import Foundation
import os

enum LiveActivityState: Sendable {
    /// Pending, active or stale: it can take content.
    case running
    /// Over, but possibly still on the Lock Screen.
    case ended
    /// Over, and on no screen.
    case dismissed
}

/// One Live Activity. Any call can block or never return.
protocol LiveActivity: Sendable {
    var id: String { get }
    var slot: Int { get }
    var state: LiveActivityState { get }
    func update(_ post: LivePost) async
    /// Asks the system to take it off every screen at once.
    func end() async
    /// Reports each new state until the task is cancelled.
    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async
}

/// The app or the phone can have no Live Activity.
struct LiveUnavailable: Error {}

struct LivePost: Sendable {
    let attributes: FramebindLiveUpdateAttributesV1
    let state: FramebindLiveUpdateAttributesV1.ContentState
    let staleDate: Date
}

/// ActivityKit, the background tasks and the clock. The tests have one of their own.
protocol LiveSystem: Sendable {
    /// Also those of an earlier run. It can block, and it is empty when the system cannot read
    /// them.
    func activities() -> [any LiveActivity]
    /// Starts an activity and can block. Throws `LiveUnavailable` when a later try would be refused
    /// too.
    func request(_ post: LivePost) throws -> any LiveActivity
    /// Runs `work`, which may block, on a thread that no other work waits for.
    func run(_ work: @escaping @Sendable () -> Void)
    /// Runs `work` off Swift's shared threads where the system allows it.
    func runAsync(_ work: @escaping @Sendable () async -> Void)
    /// How many calls of `runAsync` can block and still leave the app's tasks a thread.
    var maxBlockedCalls: Int { get }
    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void)
    /// In seconds, and very long while the app is in front.
    var backgroundTimeRemaining: Double { get }
    /// Lets the app run on when it leaves the screen, until the returned function is called. Nil
    /// when the system refuses. `onExpiry` runs when the system wants the time back.
    func beginBackgroundTask(
        onExpiry: @escaping @Sendable () -> Void
    ) -> (@Sendable () -> Void)?
}

/// The end of some activities at the same time. It succeeds when the system reports each one as
/// dismissed, and fails after `limit`.
///
/// It waits for states and not for calls, so a call that hangs holds up only its own activity. An
/// activity found after the answer is still asked to end.
final class LiveEnding: Sendable {
    /// Half of the time that Rust waits.
    static let limit: Duration = .seconds(5)
    /// The states are read this often as well, since the system may not report a change.
    static let lookInterval: Duration = .milliseconds(100)

    /// The ids of the activities that are gone, or nil when the end failed.
    typealias Finish = @Sendable (Set<String>?) -> Void

    /// The activities to end, and whether these are all.
    typealias List = @Sendable () -> (found: [any LiveActivity], isAll: Bool)

    /// Shared by all ends.
    struct Calls: Sendable {
        let ends: LiveEndCalls
        let lists: LiveGate
        let looks: LiveGate
    }

    private struct State: Sendable {
        /// Nil when the end is over.
        var finish: Finish?
        /// The list has named every activity to end.
        var isComplete = false
        var isListing = false
        var asked: Set<String> = []
        var waiting: [String: any LiveActivity] = [:]
        var gone: Set<String> = []
        var isLooking = false
        /// Something may have changed since the running look read it.
        var looksAgain = false
        /// The tasks that follow the states.
        var tasks: [Task<Void, Never>] = []

        /// Ends the waiting. The caller uses and drops what it returns outside the lock.
        mutating func close() -> State {
            let over = self
            finish = nil
            waiting = [:]
            tasks = []
            return over
        }
    }

    private let system: any LiveSystem
    private let calls: Calls
    private let list: List
    private let state: OSAllocatedUnfairLock<State>

    init(
        _ system: any LiveSystem, _ calls: Calls, list: @escaping List, finish: @escaping Finish
    ) {
        self.system = system
        self.calls = calls
        self.list = list
        state = OSAllocatedUnfairLock(initialState: State(finish: finish))
    }

    /// Ends `known` at once, without waiting for the list.
    func start(known: [any LiveActivity]) {
        system.after(Self.limit) { [weak self] in self?.fail() }
        tick()
        for activity in known { end(activity) }
        readList()
    }

    func fail() {
        let over = state.withLock { $0.close() }
        for task in over.tasks { task.cancel() }
        over.finish?(nil)
    }

    /// Asks for the end of `activity` also after the answer. The call holds this object weakly,
    /// since it may never return.
    private func end(_ activity: any LiveActivity) {
        let id = activity.id
        let (isNew, isOver) = state.withLock { state in
            let isNew = state.asked.insert(id).inserted
            let isOver = state.finish == nil
            if isNew, !isOver { state.waiting[id] = activity }
            return (isNew, isOver)
        }
        guard isNew else { return }
        calls.ends.ask(activity) { [weak self] in self?.look() }
        if !isOver { follow(activity, id) }
    }

    private func follow(_ activity: any LiveActivity, _ id: String) {
        let task = Task.detached(priority: .userInitiated) { [weak self] in
            await activity.followStates { [weak self] state in
                if state == .dismissed { self?.isGone(id) }
            }
        }
        let isOver = state.withLock { state in
            guard state.finish != nil else { return true }
            state.tasks.append(task)
            return false
        }
        if isOver { task.cancel() }
    }

    private func tick() {
        system.after(Self.lookInterval) {
            guard self.state.withLock({ $0.finish != nil }) else { return }
            self.tick()
            self.readList()
            self.look()
        }
    }

    private func readList() {
        let reads = state.withLock { state in
            guard state.finish != nil, !state.isComplete, !state.isListing else { return false }
            state.isListing = true
            return true
        }
        guard reads else { return }
        let runs = calls.lists.run {
            let (found, isAll) = self.list()
            for activity in found { self.end(activity) }
            // One of them may be dismissed already.
            if !found.isEmpty { self.look() }
            self.settle { state in
                state.isListing = false
                if isAll { state.isComplete = true }
            }
        }
        // The next tick tries again.
        if !runs { state.withLock { $0.isListing = false } }
    }

    /// Reads the states, one look at a time, so that a read that hangs holds one thread.
    private func look() {
        let waiting = state.withLock { state -> [String: any LiveActivity] in
            guard !state.isLooking else {
                state.looksAgain = true
                return [:]
            }
            state.isLooking = !state.waiting.isEmpty
            return state.waiting
        }
        guard !waiting.isEmpty else { return }
        let runs = calls.looks.run {
            for (id, activity) in waiting where activity.state == .dismissed { self.isGone(id) }
            if self.endLook() { self.look() }
        }
        // The next tick tries again.
        if !runs { _ = endLook() }
    }

    /// Whether another look is needed.
    private func endLook() -> Bool {
        state.withLock { state in
            state.isLooking = false
            defer { state.looksAgain = false }
            return state.looksAgain
        }
    }

    private func isGone(_ id: String) {
        settle { state in
            if state.waiting.removeValue(forKey: id) != nil { state.gone.insert(id) }
        }
    }

    /// Makes `change`, and finishes when every activity is gone.
    private func settle(_ change: @Sendable (inout State) -> Void) {
        let over = state.withLock { state -> State? in
            change(&state)
            guard state.finish != nil, state.isComplete, state.waiting.isEmpty else { return nil }
            return state.close()
        }
        guard let over else { return }
        for task in over.tasks { task.cancel() }
        over.finish?(over.gone)
    }
}
