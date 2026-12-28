import os

/// What became of a show or an end.
enum LiveOutcome: Sendable {
    case failed, done, removed
    /// A show: the app or the phone can start no Live Activity, and a later try would say the same.
    case unavailable
    /// An end: the system took its background task back, and it is not proven.
    case outOfTime
}

/// A call's answer, given once: a second one does nothing, and one that every path dropped is a
/// failure.
final class LiveAnswer: Sendable {
    private let told: OSAllocatedUnfairLock<(@Sendable (LiveOutcome) -> Void)?>

    init(_ told: @escaping @Sendable (LiveOutcome) -> Void) {
        self.told = OSAllocatedUnfairLock(initialState: told)
    }

    func give(_ outcome: LiveOutcome) {
        told.take()?(outcome)
    }

    deinit { give(.failed) }
}

/// The background task of one end. It is let go once, also when that comes before the system has
/// said how: the system can take the task back while it is being asked for.
final class LiveHold: Sendable {
    private struct State {
        var release: (@Sendable () -> Void)?
        var isReleased = false
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    func set(_ release: (@Sendable () -> Void)?) {
        let isReleased = state.withLock { state in
            if !state.isReleased { state.release = release }
            return state.isReleased
        }
        if isReleased { release?() }
    }

    func release() {
        let release = state.withLock { state in
            state.isReleased = true
            defer { state.release = nil }
            return state.release
        }
        release?()
    }
}

extension OSAllocatedUnfairLock {
    /// The value, once: `nil` from then on. The caller runs or drops it with the lock free.
    fileprivate func take<Value: Sendable>() -> Value? where State == Value? {
        withLock { value in
            defer { value = nil }
            return value
        }
    }
}
