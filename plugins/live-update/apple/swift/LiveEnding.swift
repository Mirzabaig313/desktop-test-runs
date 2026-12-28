import Foundation
import os

/// Where an activity is in its life.
enum LiveActivityState: Sendable {
    /// Pending, active or stale: it can take content.
    case running
    /// Over, and possibly still on the Lock Screen.
    case ended
    /// Over, and on no screen.
    case dismissed
}

/// One Live Activity. Any call may block or never return.
protocol LiveActivity: Sendable {
    var id: String { get }
    var slot: Int { get }
    var state: LiveActivityState { get }
    func update(_ post: LivePost) async
    /// Asks the system to end it and take it off every screen at once. It may block its thread.
    func end() async
    /// Tells each state the system reports, until it reports no more or the task is cancelled.
    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async
}

/// The app or the phone can have no Live Activity.
struct LiveUnavailable: Error {}

/// What a show posts.
struct LivePost: Sendable {
    let attributes: FramebindLiveUpdateAttributesV1
    let state: FramebindLiveUpdateAttributesV1.ContentState
    let staleDate: Date
}

/// ActivityKit, the background tasks and the time: what the tests stand in for.
protocol LiveSystem: Sendable {
    /// Every activity of these attributes, those of an earlier run included. It may block. It is empty
    /// also when the system cannot read them, and does not say so.
    func activities() -> [any LiveActivity]
    /// Starts an activity. It may block. It throws `LiveUnavailable` when no later try can do better.
    func request(_ post: LivePost) throws -> any LiveActivity
    /// Runs `work`, which may block, on a thread that no other work waits for.
    func run(_ work: @escaping @Sendable () -> Void)
    /// Runs `work`, whose calls may block their thread, off Swift's shared threads where it can.
    func runAsync(_ work: @escaping @Sendable () async -> Void)
    /// How many calls of `runAsync` may block at a time and leave the app's other tasks a thread.
    var maxBlockedCalls: Int { get }
    /// Runs `work`, which does not block, after `delay`.
    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void)
    /// How long the system still lets the app run once it left the screen, in seconds: very long while
    /// it is in front.
    var backgroundTimeRemaining: Double { get }
    /// Asks the system to let the app run on when it leaves the screen, until what this returns is
    /// called; `nil` when the system refuses. `onExpiry` is called when the system wants the time
    /// back.
    func beginBackgroundTask(
        onExpiry: @escaping @Sendable () -> Void
    ) -> (@Sendable () -> Void)?
}

/// The end of some activities, all at the same time: it succeeds when the system says that each is
/// dismissed, and fails `limit` after its start.
///
/// It waits for no call, and only the states count. So a call that hangs costs the end its own
/// activity's proof and nothing else. What is over is the waiting: an activity that the end finds
/// after its answer is still asked to end.
final class LiveEnding: Sendable {
    /// Half of what Rust waits for the answer.
    static let limit: Duration = .seconds(5)
    /// How often the states are read, and a list that proved nothing: the system may report none.
    static let lookInterval: Duration = .milliseconds(100)

    /// Told once how the end went: the ids of the activities that are gone, or `nil`.
    typealias Finish = @Sendable (Set<String>?) -> Void

    /// What the system lists of the activities to end, and whether that is all of them.
    typealias List = @Sendable () -> (found: [any LiveActivity], isAll: Bool)

    /// The threads and calls that all ends share.
    struct Calls: Sendable {
        let ends: LiveEndCalls
        let lists: LiveGate
        let looks: LiveGate
    }

    private struct State: Sendable {
        /// `nil` when the end is over.
        var finish: Finish?
        /// Every activity is in `waiting` or `gone`, and no more come.
        var isComplete = false
        var isListing = false
        /// Every activity that was asked to end, by its id.
        var asked: Set<String> = []
        var waiting: [String: any LiveActivity] = [:]
        var gone: Set<String> = []
        var isLooking = false
        /// Something may have changed since the running look read it.
        var looksAgain = false
        /// They follow the states.
        var tasks: [Task<Void, Never>] = []

        /// Lets go of everything the end waits with, the activities and their texts too. The caller
        /// runs and drops what this returns with the lock free.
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

    /// Ends `known` and what the list finds. `known` does not wait for the list.
    func start(known: [any LiveActivity]) {
        system.after(Self.limit) { [weak self] in self?.fail() }
        tick()
        for activity in known { end(activity) }
        readList()
    }

    /// The end is over, and unproven.
    func fail() {
        let over = state.withLock { $0.close() }
        for task in over.tasks { task.cancel() }
        over.finish?(nil)
    }

    /// Asks the system to end `activity`, also when the end is over. The call holds the end weakly:
    /// one that never returns keeps no end alive.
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

    /// Hears each state that the system reports, until the end is over.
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

    /// Reads the list, until it is said to be all.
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
            // One that is dismissed already is seen now.
            if !found.isEmpty { self.look() }
            self.settle { state in
                state.isListing = false
                if isAll { state.isComplete = true }
            }
        }
        // The next tick tries again.
        if !runs { state.withLock { $0.isListing = false } }
    }

    /// Reads the states, one look at a time: a read that hangs holds one thread.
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

    /// Whether something may have changed since the look read it.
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

    /// Makes `change`, and finishes the end when every activity is gone.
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
