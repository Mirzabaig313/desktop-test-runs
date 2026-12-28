import Foundation
import os

/// Runs calls that may never return on threads of their own, at most `limit` at a time.
final class LiveGate: Sendable {
    private let system: any LiveSystem
    private let limit: Int
    private let open = OSAllocatedUnfairLock(initialState: 0)

    init(_ system: any LiveSystem, limit: Int) {
        self.system = system
        self.limit = limit
    }

    /// False when `limit` calls are running.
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

/// Asks the system to end activities. ActivityKit's `end` can block its thread, so an activity has
/// one such call at a time and at most `limit` have one. The others wait here and are asked even
/// when their end is over.
final class LiveEndCalls: Sendable {
    typealias Returned = @Sendable () -> Void

    private struct Call: Sendable {
        let activity: any LiveActivity
        /// From the last end that asked. The others read the state themselves.
        var returned: Returned
        /// Another end asked while the call ran, which the system may have refused already.
        var asksAgain = false
    }

    private struct State: Sendable {
        var open: [String: Call] = [:]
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

/// Runs tasks on a dispatch queue, since Swift's shared threads are as few as the cores and a
/// blocked call would hold one.
@available(iOS 18.0, macOS 15.0, *)
final class LiveExecutor: TaskExecutor {
    private let queue: DispatchQueue

    /// `queue` has to be concurrent.
    init(_ queue: DispatchQueue) {
        self.queue = queue
    }

    func enqueue(_ job: consuming ExecutorJob) {
        let job = UnownedJob(job)
        queue.async { job.runSynchronously(on: self.asUnownedTaskExecutor()) }
    }
}
