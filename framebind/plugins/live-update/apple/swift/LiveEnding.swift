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
    /// Asks the system to end it and take it off every screen at once.
    func end() async
    /// Tells each state the system reports, until it reports no more or the task is cancelled.
    func followStates(_ told: @escaping @Sendable (LiveActivityState) -> Void) async
}

/// What a show posts.
struct LivePost: Sendable {
    let attributes: LiveAttributes
    let state: LiveAttributes.ContentState
    let staleDate: Date
}

/// ActivityKit, the background tasks and the time: what the tests stand in for.
protocol LiveSystem: Sendable {
    /// Every activity of these attributes, those of an earlier run included. It may block.
    func activities() -> [any LiveActivity]
    /// Starts an activity. It may block.
    func request(_ post: LivePost) throws -> any LiveActivity
    /// Runs `work`, which may block, on a thread that no other work waits for.
    func run(_ work: @escaping @Sendable () -> Void)
    /// Runs `work`, which does not block, after `delay`.
    func after(_ delay: Duration, _ work: @escaping @Sendable () -> Void)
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
/// It waits for no call: each has a thread or a task of its own, and only what one brings counts. So
/// a call that hangs costs the end its own activity's proof and nothing else.
final class LiveEnding: Sendable {
    /// Half of what Rust waits for the answer.
    static let limit: Duration = .seconds(5)
    /// How often the states are read: the system may report none.
    static let lookInterval: Duration = .milliseconds(100)

    /// Told once how the end went: the ids of the activities that are gone, or `nil`.
    typealias Finish = @Sendable (Set<String>?) -> Void

    private struct State {
        /// `nil` when the end is over.
        var finish: Finish?
        /// Every activity is in `waiting` or `gone`, and no more come.
        var isComplete = false
        var waiting: [String: any LiveActivity] = [:]
        var gone: Set<String> = []
        var isLooking = false
        /// Something may have changed since the running look read it.
        var looksAgain = false
        var tasks: [Task<Void, Never>] = []

        /// Lets go of everything the end holds, the activities and their texts too. The caller runs
        /// and drops what this returns with the lock free.
        mutating func close() -> State {
            let over = self
            finish = nil
            waiting = [:]
            tasks = []
            return over
        }
    }

    private let system: any LiveSystem
    private let state: OSAllocatedUnfairLock<State>
    private let onClosed: @Sendable () -> Void

    /// `onClosed` is called when nothing of the end runs any more: its last call has returned too.
    init(
        _ system: any LiveSystem, onClosed: @escaping @Sendable () -> Void, finish: @escaping Finish
    ) {
        self.system = system
        self.onClosed = onClosed
        state = OSAllocatedUnfairLock(uncheckedState: State(finish: finish))
    }

    deinit { onClosed() }

    /// Ends `known` and what `list` finds, which may block. `known` does not wait for `list`.
    func start(known: [any LiveActivity], list: @escaping @Sendable () -> [any LiveActivity]) {
        system.after(Self.limit) { [weak self] in self?.fail() }
        tick()
        for activity in known { end(activity) }
        system.run {
            for activity in list() where activity.state != .dismissed { self.end(activity) }
            self.settle { $0.isComplete = true }
        }
    }

    /// The end is over, and unproven.
    func fail() {
        let over = state.withLockUnchecked { $0.close() }
        for task in over.tasks { task.cancel() }
        over.finish?(nil)
    }

    private func end(_ activity: any LiveActivity) {
        let isNew = state.withLockUnchecked { state in
            guard state.finish != nil, !state.gone.contains(activity.id) else { return false }
            return state.waiting.updateValue(activity, forKey: activity.id) == nil
        }
        guard isNew else { return }
        keep(
            Task.detached(priority: .userInitiated) {
                await activity.end()
                self.look()
            })
        keep(
            Task.detached(priority: .userInitiated) {
                await activity.followStates { state in
                    if state == .dismissed { self.isGone(activity.id) }
                }
            })
    }

    /// Holds `task` to cancel it when the end is over.
    private func keep(_ task: Task<Void, Never>) {
        let isOver = state.withLockUnchecked { state in
            guard state.finish != nil else { return true }
            state.tasks.append(task)
            return false
        }
        if isOver { task.cancel() }
    }

    private func tick() {
        system.after(Self.lookInterval) {
            guard self.state.withLockUnchecked({ $0.finish != nil }) else { return }
            self.tick()
            self.look()
        }
    }

    /// Reads the states, one look at a time: a read that hangs holds one thread.
    private func look() {
        let waiting = state.withLockUnchecked { state -> [any LiveActivity] in
            guard !state.isLooking else {
                state.looksAgain = true
                return []
            }
            guard !state.waiting.isEmpty else { return [] }
            state.isLooking = true
            return Array(state.waiting.values)
        }
        guard !waiting.isEmpty else { return }
        system.run {
            for activity in waiting where activity.state == .dismissed { self.isGone(activity.id) }
            let again = self.state.withLockUnchecked { state in
                state.isLooking = false
                defer { state.looksAgain = false }
                return state.looksAgain
            }
            if again { self.look() }
        }
    }

    private func isGone(_ id: String) {
        settle { state in
            if state.waiting.removeValue(forKey: id) != nil { state.gone.insert(id) }
        }
    }

    /// Makes `change`, and finishes the end when every activity is gone.
    private func settle(_ change: @Sendable (inout State) -> Void) {
        let over = state.withLockUnchecked { state -> State? in
            change(&state)
            guard state.isComplete, state.waiting.isEmpty else { return nil }
            return state.close()
        }
        guard let over else { return }
        for task in over.tasks { task.cancel() }
        over.finish?(over.gone)
    }
}
