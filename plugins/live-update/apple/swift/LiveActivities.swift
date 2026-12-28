import os

/// The Live Activities of this process. Shows run one after the other, and ends start at once.
///
/// The system's list of activities is also empty when it cannot be read. So every activity that a
/// show started or a list named is remembered until it is dismissed, and an empty list is believed
/// only after a list has named one, or `emptyListProof` after the first read.
final class LiveActivities: Sendable {
    /// The most activities whose `end` has not returned. Others wait for one of them.
    static let maxOpenEndCalls = 8
    /// The most threads that a hanging list can hold. An end past it tries again at each tick.
    static let maxOpenLists = 4
    /// The most threads that a hanging read of a state can hold.
    static let maxOpenLooks = 8
    /// The system may not have the list ready just after a launch.
    static let emptyListProof: Duration = .seconds(1)

    /// iOS kills an app whose background task begins when its time is almost over. So none is held
    /// with less time left, or for this long after the system took one back. The same as `REST_MS`
    /// in `framebind-notice-center`.
    static let restSeconds: Double = 10

    private struct Show: Sendable {
        let slot: Int
        let isFirst: Bool
        let post: LivePost
        let answer: LiveAnswer
    }

    /// An activity that may still be on a screen.
    private struct Known: Sendable {
        let activity: any LiveActivity
        let slot: Int
        /// Counts the activities this process started. 0 for one that only the list named.
        let number: Int
    }

    private struct State: Sendable {
        /// Rust sends no more shows while 16 are unanswered.
        var waiting: [Show] = []
        var isShowing = false
        /// The slot of the running show, and whether an end of that slot came meanwhile.
        var current: (slot: Int, isEnded: Bool)?
        var known: [String: Known] = [:]
        /// The id of the activity that each slot's last first show started.
        var started: [Int: String] = [:]
        /// Whether a background task may begin, from Rust's last end.
        var mayHoldApp = false
        /// The system took a task back less than `restSeconds` ago.
        var rests = false
        var startCount = 0
        var isEmptyListBelieved = false
        /// `emptyListProof` is running.
        var waitsForProof = false

        /// The activities of `slots`, or all of them for nil.
        func activities(in slots: Set<Int>?) -> [any LiveActivity] {
            known.values.filter { slots?.contains($0.slot) ?? true }.map(\.activity)
        }
    }

    private let system: any LiveSystem
    private let calls: LiveEnding.Calls
    private let state = OSAllocatedUnfairLock(initialState: State())

    init(_ system: any LiveSystem) {
        self.system = system
        calls = LiveEnding.Calls(
            ends: LiveEndCalls(system, limit: min(Self.maxOpenEndCalls, system.maxBlockedCalls)),
            lists: LiveGate(system, limit: Self.maxOpenLists),
            looks: LiveGate(system, limit: Self.maxOpenLooks))
    }

    // MARK: Shows

    /// Queues `post`, and runs the queue when nothing else does.
    func show(isFirst: Bool, _ post: LivePost, _ answer: LiveAnswer) {
        guard post.attributes.fits(post.state) else {
            answer.give(.failed)
            return
        }
        let show = Show(
            slot: post.attributes.slot, isFirst: isFirst, post: post, answer: answer)
        let begins = state.withLock { state in
            state.waiting.append(show)
            defer { state.isShowing = true }
            return !state.isShowing
        }
        guard begins else { return }
        system.runAsync {
            while let show = self.nextShow() { show.answer.give(await self.take(show)) }
        }
    }

    private func nextShow() -> Show? {
        state.withLock { state in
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
        let started = state.withLock { state in
            state.started[show.slot].flatMap { state.known[$0]?.activity }
        }
        guard let started, await onThreadOfItsOwn({ started.state }) == .running, !isEnded else {
            return .removed
        }
        await started.update(show.post)
        return .done
    }

    private func request(_ show: Show) -> LiveOutcome {
        // An end came while the slot was cleared, so its text is not posted at all.
        guard !isEnded else { return .removed }
        let activity: any LiveActivity
        do {
            activity = try system.request(show.post)
        } catch is LiveUnavailable {
            return .unavailable
        } catch {
            return .failed
        }
        let id = activity.id
        let isEnded = state.withLock { state in
            state.startCount += 1
            state.known[id] = Known(activity: activity, slot: show.slot, number: state.startCount)
            state.started[show.slot] = id
            return state.current?.isEnded ?? false
        }
        // An end came while the system started the activity, and may have missed it.
        if isEnded { endAtOnce([activity], list: { ([], true) }, answer: nil) }
        return .done
    }

    private var isEnded: Bool {
        state.withLock { $0.current?.isEnded ?? false }
    }

    private func endLeftovers(of slot: Int) async -> Bool {
        let (known, count) = state.withLock { ($0.activities(in: [slot]), $0.startCount) }
        return await withCheckedContinuation { continuation in
            makeEnding(list: { self.list([slot], upTo: count) }) { gone in
                continuation.resume(returning: gone != nil)
            }.start(known: known)
        }
    }

    /// A call that blocks would hold one of Swift's few shared threads.
    private func onThreadOfItsOwn<Value: Sendable>(
        _ work: @escaping @Sendable () -> Value
    ) async -> Value {
        await withCheckedContinuation { continuation in
            system.run { continuation.resume(returning: work()) }
        }
    }

    // MARK: Ends

    /// Ends the activities of `slots`, or all of them for nil. A show of them that still waits is
    /// answered as removed. `holdsApp` allows a background task.
    func end(_ slots: Set<Int>?, holdsApp: Bool, _ answer: LiveAnswer) {
        let (over, known, count) = state.withLock { state in
            state.mayHoldApp = holdsApp && !state.rests
            let isIn = { (slot: Int) in slots?.contains(slot) ?? true }
            if let current = state.current, isIn(current.slot) { state.current?.isEnded = true }
            let over = state.waiting.filter { isIn($0.slot) }
            state.waiting.removeAll { isIn($0.slot) }
            return (over, state.activities(in: slots), state.startCount)
        }
        for show in over { show.answer.give(.removed) }
        endAtOnce(known, list: { self.list(slots, upTo: count) }, answer: answer)
    }

    /// Holds a background task until the end is over. The activities are asked to end first, since
    /// the system refuses a task when it is about to suspend the app.
    private func endAtOnce(
        _ known: [any LiveActivity], list: @escaping LiveEnding.List, answer: LiveAnswer?
    ) {
        let hold = LiveHold()
        let ending = makeEnding(list: list) { gone in
            answer?.give(gone == nil ? .failed : .done)
            hold.release()
        }
        ending.start(known: known)
        guard state.withLock({ $0.mayHoldApp }) else { return }
        hold.set(
            system.beginBackgroundTask {
                self.rest()
                answer?.give(.outOfTime)
                ending.fail()
            })
        // Read after the task began: without one the value means nothing.
        if system.backgroundTimeRemaining < Self.restSeconds { hold.release() }
    }

    /// The system took a task back. Rust may not know yet, so its next end can still allow one.
    private func rest() {
        state.withLock { state in
            state.mayHoldApp = false
            state.rests = true
        }
        system.after(.seconds(Self.restSeconds)) { self.state.withLock { $0.rests = false } }
    }

    private func makeEnding(
        list: @escaping LiveEnding.List, finish: @escaping LiveEnding.Finish
    ) -> LiveEnding {
        LiveEnding(system, calls, list: list) { gone in
            if let gone { self.forget(gone) }
            finish(gone)
        }
    }

    private func forget(_ gone: Set<String>) {
        let forgotten = state.withLock { state in
            defer {
                state.known = state.known.filter { !gone.contains($0.key) }
                state.started = state.started.filter { !gone.contains($0.value) }
            }
            return state.known
        }
        // The texts in them are released here, outside the lock.
        _ = forgotten
    }

    /// What the system lists of `slots`. It leaves out the activities that this process started
    /// after its first `count`, which belong to a live update that began after the end.
    private func list(
        _ slots: Set<Int>?, upTo count: Int
    ) -> (found: [any LiveActivity], isAll: Bool) {
        let isBelieved = state.withLock { $0.isEmptyListBelieved }
        let listed = system.activities()
        let named = listed.map { (id: $0.id, slot: $0.slot, activity: $0) }
            .filter { slots?.contains($0.slot) ?? true }
        let (found, waits) = state.withLock { state in
            for (id, slot, activity) in named where state.known[id] == nil {
                state.known[id] = Known(activity: activity, slot: slot, number: 0)
            }
            let found = named.filter { state.known[$0.id].map { $0.number <= count } ?? true }
            if !listed.isEmpty { state.isEmptyListBelieved = true }
            let waits = listed.isEmpty && !isBelieved && !state.waitsForProof
            if waits { state.waitsForProof = true }
            return (found.map(\.activity), waits)
        }
        if waits {
            system.after(Self.emptyListProof) {
                self.state.withLock { $0.isEmptyListBelieved = true }
            }
        }
        return (found, isBelieved || !listed.isEmpty)
    }
}
