import os

/// The live updates' activities of this process: shows one after the other, ends at once.
///
/// It keeps the activity each slot's first show started, because the system's own list may not have a
/// new one yet, and because a later show updates that one and no other.
final class LiveActivities: Sendable {
    /// The most ends with a call that has not returned, those already answered as failed included.
    /// One more fails with nothing asked: the system has then left all of them hanging.
    static let maxOpenEnds = 32

    private struct Show: Sendable {
        let slot: Int
        let isFirst: Bool
        let post: LivePost
        let answer: LiveAnswer
    }

    private struct State {
        /// Their turn has not come. Rust sends no more while 16 are unanswered.
        var waiting: [Show] = []
        var isShowing = false
        /// The slot of the show that has its turn, and whether an end came since that turn.
        var current: (slot: Int, isEnded: Bool)?
        var started: [Int: any LiveActivity] = [:]
        var openEnds = 0
    }

    private let system: any LiveSystem
    private let state = OSAllocatedUnfairLock(uncheckedState: State())

    init(_ system: any LiveSystem) {
        self.system = system
    }

    // MARK: Shows

    /// Shows `post` in its slot when the shows before it are over.
    func show(isFirst: Bool, _ post: LivePost, _ answer: LiveAnswer) {
        guard post.attributes.fits(post.state) else {
            answer.give(.failed)
            return
        }
        let show = Show(
            slot: post.attributes.slot, isFirst: isFirst, post: post, answer: answer)
        let begins = state.withLockUnchecked { state in
            state.waiting.append(show)
            defer { state.isShowing = true }
            return !state.isShowing
        }
        guard begins else { return }
        Task.detached(priority: .userInitiated) {
            while let show = self.nextShow() { show.answer.give(await self.take(show)) }
        }
    }

    private func nextShow() -> Show? {
        state.withLockUnchecked { state in
            guard !state.waiting.isEmpty else {
                state.isShowing = false
                state.current = nil
                return nil
            }
            let show = state.waiting.removeFirst()
            state.current = (show.slot, false)
            return show
        }
    }

    private func take(_ show: Show) async -> LiveOutcome {
        guard show.isFirst else { return await update(show) }
        // Nothing of the slot's last live update stays beside the new one.
        guard await endLeftovers(of: show.slot) else { return .failed }
        return await onThreadOfItsOwn { self.request(show) }
    }

    private func update(_ show: Show) async -> LiveOutcome {
        let started = state.withLockUnchecked { $0.started[show.slot] }
        guard let started, await onThreadOfItsOwn({ started.state }) == .running, !isEnded else {
            return .removed
        }
        await started.update(show.post)
        return .done
    }

    private func request(_ show: Show) -> LiveOutcome {
        // An end that came while the slot was cleared: the ended text is not posted at all.
        guard !isEnded else { return .removed }
        guard let activity = try? system.request(show.post) else { return .failed }
        let isEnded = state.withLockUnchecked { state in
            state.started[show.slot] = activity
            return state.current?.isEnded ?? false
        }
        // An end that came while the system took it may not have found it. Rust ends it again when it
        // hears of it, which a suspended app does not.
        if isEnded { endAtOnce([activity], list: { [] }, answer: nil) }
        return .done
    }

    /// Whether an end of its slot came since the running show had its turn.
    private var isEnded: Bool {
        state.withLockUnchecked { $0.current?.isEnded ?? false }
    }

    private func endLeftovers(of slot: Int) async -> Bool {
        await withCheckedContinuation { continuation in
            let ending = makeEnding { gone in continuation.resume(returning: gone != nil) }
            guard let ending else {
                continuation.resume(returning: false)
                return
            }
            ending.start(known: started(in: [slot])) { self.list([slot]) }
        }
    }

    /// Swift's own threads are few, and a call into the system that blocks would hold one.
    private func onThreadOfItsOwn<Value: Sendable>(
        _ work: @escaping @Sendable () -> Value
    ) async -> Value {
        await withCheckedContinuation { continuation in
            system.run { continuation.resume(returning: work()) }
        }
    }

    // MARK: Ends

    /// Ends every activity of `slots`, or every one there is with `nil`. A show of them whose turn has
    /// not come is over, with nothing posted.
    func end(_ slots: Set<Int>?, _ answer: LiveAnswer) {
        let over = state.withLockUnchecked { state in
            let isIn = { (slot: Int) in slots?.contains(slot) ?? true }
            if let current = state.current, isIn(current.slot) { state.current?.isEnded = true }
            let over = state.waiting.filter { isIn($0.slot) }
            state.waiting.removeAll { isIn($0.slot) }
            return over
        }
        for show in over { show.answer.give(.removed) }
        endAtOnce(started(in: slots), list: { self.list(slots) }, answer: answer)
    }

    /// Holds a background task from now until `answer` has been given.
    private func endAtOnce(
        _ known: [any LiveActivity],
        list: @escaping @Sendable () -> [any LiveActivity], answer: LiveAnswer?
    ) {
        let hold = LiveHold()
        let ending = makeEnding { gone in
            answer?.give(gone == nil ? .failed : .done)
            hold.release()
        }
        guard let ending else {
            answer?.give(.failed)
            return
        }
        hold.set(system.beginBackgroundTask { ending.fail() })
        ending.start(known: known, list: list)
    }

    /// `nil` with `maxOpenEnds` open.
    private func makeEnding(_ finish: @escaping LiveEnding.Finish) -> LiveEnding? {
        let hasRoom = state.withLockUnchecked { state in
            guard state.openEnds < Self.maxOpenEnds else { return false }
            state.openEnds += 1
            return true
        }
        guard hasRoom else { return nil }
        return LiveEnding(
            system,
            onClosed: { self.state.withLockUnchecked { $0.openEnds -= 1 } },
            finish: { gone in
                if let gone { self.forget(gone) }
                finish(gone)
            })
    }

    /// Lets go of the activities that are gone, and of the texts in them.
    private func forget(_ gone: Set<String>) {
        let forgotten = state.withLockUnchecked { state in
            defer { state.started = state.started.filter { !gone.contains($0.value.id) } }
            return state.started
        }
        // They drop here, with the lock free.
        _ = forgotten
    }

    private func started(in slots: Set<Int>?) -> [any LiveActivity] {
        state.withLockUnchecked { state in
            state.started.filter { slots?.contains($0.key) ?? true }.map(\.value)
        }
    }

    private func list(_ slots: Set<Int>?) -> [any LiveActivity] {
        system.activities().filter { slots?.contains($0.slot) ?? true }
    }
}
