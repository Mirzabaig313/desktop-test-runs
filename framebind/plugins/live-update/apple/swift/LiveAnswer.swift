import os

enum LiveOutcome: Sendable {
    case failed, done, removed
    /// For a show: a later try would be refused too.
    case unavailable
    /// For an end: the system took its background task back.
    case outOfTime
}

/// The answer of one call. Only the first one counts, and without any the call has failed.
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

/// The background task of one end. `release` can come before `set`, since the system can take the
/// task back while it is being asked for.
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
    /// The value once, and nil from then on. The caller uses it outside the lock.
    fileprivate func take<Value: Sendable>() -> Value? where State == Value? {
        withLock { value in
            defer { value = nil }
            return value
        }
    }
}
