import Foundation
import os

/// Threads for calls into the system that may never return, at most `limit` of them at a time.
final class LiveGate: Sendable {
    private let system: any LiveSystem
    private let limit: Int
    private let open = OSAllocatedUnfairLock(initialState: 0)

    init(_ system: any LiveSystem, limit: Int) {
        self.system = system
        self.limit = limit
    }

    /// Runs `work` on a thread of its own, or answers false with `limit` running: the caller tries
    /// again later.
    func run(_ work: @escaping @Sendable () -> Void) -> Bool {
        let limit = self.limit
        let hasRoom = open.withLock { open in
            guard open < limit else { return false }
            open += 1
            return true
        }
        guard hasRoom else { return false }
        system.run {
            work()
            self.open.withLock { $0 -= 1 }
        }
        return true
    }
}

/// The calls that ask the system to end an activity.
///
/// ActivityKit's `end` can block its thread for as long as the system does not answer. So an activity
/// has one such call at a time, and at most `limit` activities have one. An activity past the limit
/// waits here until a call returns, and is asked for then, whatever became of the end that asked.
/// Nobody waits for a call: an end's proof is the activity's state.
final class LiveEndCalls: Sendable {
    /// Called when the call has returned.
    typealias Returned = @Sendable () -> Void

    private struct Call: Sendable {
        let activity: any LiveActivity
        /// The last end's that asked: the others read the state by themselves.
        var returned: Returned
        /// An end asked while the call ran: what it asks for may have been refused already.
        var asksAgain = false
    }

    private struct State: Sendable {
        var open: [String: Call] = [:]
        /// In the order they came, one for an activity.
        var waiting: [Call] = []
    }

    private let system: any LiveSystem
    private let limit: Int
    private let state = OSAllocatedUnfairLock(initialState: State())

    init(_ system: any LiveSystem, limit: Int) {
        self.system = system
        self.limit = limit
    }

    func ask(_ activity: any LiveActivity, returned: @escaping Returned) {
        let id = activity.id
        let limit = self.limit
        let begins = state.withLock { state in
            if state.open[id] != nil {
                state.open[id]?.returned = returned
                state.open[id]?.asksAgain = true
                return false
            }
            if let place = state.waiting.firstIndex(where: { $0.activity.id == id }) {
                state.waiting[place].returned = returned
                return false
            }
            let call = Call(activity: activity, returned: returned)
            guard state.open.count < limit else {
                state.waiting.append(call)
                return false
            }
            state.open[id] = call
            return true
        }
        if begins { begin(activity) }
    }

    private func begin(_ activity: any LiveActivity) {
        system.runAsync {
            await activity.end()
            self.isOver(activity.id)
        }
    }

    private func isOver(_ id: String) {
        let (over, next) = state.withLock { state -> (Call?, Call?) in
            let over = state.open.removeValue(forKey: id)
            if var again = over, again.asksAgain {
                again.asksAgain = false
                state.waiting.append(again)
            }
            guard !state.waiting.isEmpty else { return (over, nil) }
            let next = state.waiting.removeFirst()
            state.open[next.activity.id] = next
            return (over, next)
        }
        if let next { begin(next.activity) }
        over?.returned()
    }
}

/// Runs tasks on threads of a dispatch queue in place of Swift's shared ones, which are as few as the
/// processor's cores: a call that blocks there holds up every task of the app.
@available(iOS 18.0, macOS 15.0, *)
final class LiveExecutor: TaskExecutor {
    private let queue: DispatchQueue

    /// `queue` is concurrent.
    init(_ queue: DispatchQueue) {
        self.queue = queue
    }

    func enqueue(_ job: consuming ExecutorJob) {
        let job = UnownedJob(job)
        queue.async { job.runSynchronously(on: self.asUnownedTaskExecutor()) }
    }
}
