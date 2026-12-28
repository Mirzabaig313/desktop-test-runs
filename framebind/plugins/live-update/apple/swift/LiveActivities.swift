import os

/// The live updates' activities of this process: shows one after the other, ends at once.
///
/// **What counts as gone.** The system's list does not say when it cannot be read: it is empty then.
/// So every activity that a show started or a list named is remembered until it is dismissed, and an
/// end covers it whatever the list says later. An activity that no list ever named cannot be known. An
/// empty list is therefore believed only after the list has once held one in this process, or was
/// empty for `emptyListProof` from its first read on.
final class LiveActivities: Sendable {
    /// The most activities whose `end` has not returned. One more waits for one of them.
    static let maxOpenEndCalls = 8
    /// The most threads that a hanging list holds. An end past it asks what is known to end, tries
    /// again at each tick, and fails when it is out of time.
    static let maxOpenLists = 4
    /// The most threads that a hanging read of a state holds. A look past it is made at a later tick.
    static let maxOpenLooks = 8
    /// How long the list is read again before "empty" is believed, once in a process: just after a
    /// launch the system may not have it ready.
    static let emptyListProof: Duration = .seconds(1)

    /// No background task begins for this long after the system took one back, and none is kept with
    /// less of the app's time left. The twin of `REST_MS` in `framebind-notice-center`.
    static let restSeconds: Double = 10

    private struct Show: Sendable {
        let slot: Int
        let isFirst: Bool
        let post: LivePost
        let answer: LiveAnswer
    }

    /// An activity that is not known to be gone.
    private struct Known: Sendable {
        let activity: any LiveActivity
        let slot: Int
        /// Counts the activities that this process started; 0 for one that the list named.
        let number: Int
    }

    private struct State: Sendable {
        /// Their turn has not come. Rust sends no more while 16 are unanswered.
        var waiting: [Show] = []
        var isShowing = false
        /// The slot of the show that has its turn, and whether an end came since that turn.
        var current: (slot: Int, isEnded: Bool)?
        var known: [String: Known] = [:]
        /// The activity that each slot's last first show started: later shows update it.
        var started: [Int: String] = [:]
        /// Whether a background task may begin: as the last end said, and not after an expiry.
        var mayHoldApp = false
        /// The system took a task back less than `restSeconds` ago.
        var rests = false
        /// How many activities this process started.
        var startCount = 0
        var isEmptyListBelieved = false
        /// The time runs after which an empty list is believed.
        var waitsForProof = false

        /// The activities of `slots`, or all with `nil`, that are not known to be gone.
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

    /// Shows `post` in its slot when the shows before it are over.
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
        // An end that came while the slot was cleared: the ended text is not posted at all.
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
        // An end that came while the system took it may not have found it. Rust ends it again when it
        // hears of it, which a suspended app does not.
        if isEnded { endAtOnce([activity], list: { ([], true) }, answer: nil) }
        return .done
    }

    /// Whether an end of its slot came since the running show had its turn.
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
    ///
    /// `holdsApp` says whether a background task may begin now, which Rust knows of the whole app:
    /// one that begins just after the system took such time back is never told of its end, and the
    /// system kills the app for it.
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

    /// Holds a background task until `answer` has been given. The activities are asked to end first:
    /// the system refuses the task to an app that it is about to suspend, which is over in no time.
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
        // The limit is the app's: a task of its own can have run out, which nobody tells. Asked now
        // and not before: what the system says of an app with no task is not known.
        if system.backgroundTimeRemaining < Self.restSeconds { hold.release() }
    }

    /// The system took a task back. An end that Rust sent before it heard of that says `true` still.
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

    /// Lets go of the activities that are gone, and of the texts in them.
    private func forget(_ gone: Set<String>) {
        let forgotten = state.withLock { state in
            defer {
                state.known = state.known.filter { !gone.contains($0.key) }
                state.started = state.started.filter { !gone.contains($0.value) }
            }
            return state.known
        }
        // They drop here, with the lock free.
        _ = forgotten
    }

    /// What the system lists of `slots`, without the activities that this process started after its
    /// first `count`: a list that comes late may name one of a live update that began after the end.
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
