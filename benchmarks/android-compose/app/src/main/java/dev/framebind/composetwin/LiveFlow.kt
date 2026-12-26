package dev.framebind.composetwin

import java.util.concurrent.atomic.AtomicInteger

/**
 * What the Live update page decides, as plain Kotlin with no Android and no thread of its own: the
 * reads before a post and their order, the removed rule, one show in flight ([LivePacer]), the id
 * a cancel names, and when "Advance every second" goes off. It does what the Live Updates
 * plugin's `show`, `end`, `endAll` and `onDetach` do, on a [LiveNotifications] the tests fake.
 *
 * Threads: every method runs on the worker thread (the plugin's `plugin-bg`) except [close],
 * which the page calls on the main thread as the plugin's `onDetach` runs there. The state
 * (the live update in play, the pacer, the step counter) is confined to the worker; the one
 * thing both threads touch is the id of the notification Android may hold, [known], so a close
 * can cancel it without a read.
 *
 * [schedule] runs a job on the worker after a delay and says whether it could; [showState] and
 * [showAuto] publish the state line and the "Advance every second" switch. Nothing is logged and
 * no text is kept: the strings are the model's fixed ones.
 */
class LiveFlow(
    private val notifications: LiveNotifications,
    private val platformLevel: Int,
    private val lock: () -> LockChoice,
    private val schedule: (Long, Runnable) -> Boolean,
    private val showState: (String) -> Unit,
    private val showAuto: (Boolean) -> Unit,
) {
    /** The live update in play. */
    private class Run(val id: Int, val sample: Sample) {
        val pacer = LivePacer<LiveContent>()
        var value = 0
        var posted = false
        var state: LiveState = LiveState.Starting

        val isOver: Boolean
            get() = sample == Sample.COUNTDOWN ||
                !(state is LiveState.Starting || state is LiveState.Shown)

        fun end() {
            state = LiveState.Ended
            pacer.clear()
        }
    }

    /** The id Android may hold a notification for, as the plugin's `known`; [NO_ID] for none. */
    private val known = AtomicInteger(NO_ID)

    @Volatile private var closed = false

    private var run: Run? = null
    private var lastId = 0
    private var autoRun = 0

    /** Replaces the live update in play with a new one of [sample], its lock mode [choice]. */
    fun start(sample: Sample, choice: LockChoice) {
        endRun()
        val live = Run(++lastId, sample)
        run = live
        showState(LiveUpdateModel.stateText(LiveState.Starting))
        show(live, LiveUpdateModel.content(sample, 0, choice))
    }

    /** Ends the live update in play, so the state line says [line]: why nothing started. */
    fun refuse(line: String) {
        endRun()
        stopAuto()
        showState(line)
    }

    /** Moves the bar one step and sends the update; a countdown has no bar. */
    fun advance(choice: LockChoice) = step(choice)

    /** Ends the live update in play, if any. */
    fun end() {
        if (endRun()) showState(LiveUpdateModel.stateText(LiveState.Ended))
        stopAuto()
    }

    /** Cancels the id the page knows; the live update stays in play, ended. */
    fun endAll() {
        cancelKnown()
        run?.let {
            it.end()
            showState(LiveUpdateModel.stateText(LiveState.Ended))
        }
        stopAuto()
    }

    /** Main thread. The page left the screen: cancels the id the page knows, as `onDetach`. */
    fun close() {
        closed = true
        cancelKnown()
    }

    /** Starts a run of steps, once a second, unless there is nothing to step. */
    fun startAuto() {
        autoRun++
        if (run?.isOver != false) {
            showAuto(false)
            return
        }
        scheduleAuto(autoRun)
    }

    /** Ends the run of steps at once: a step already scheduled does nothing. */
    fun stopAuto() {
        autoRun++
        showAuto(false)
    }

    private fun scheduleAuto(runNumber: Int) {
        val scheduled = schedule(LiveUpdateModel.AUTO_STEP_MS) {
            if (runNumber == autoRun) autoStep(runNumber)
        }
        if (!scheduled) showAuto(false)
    }

    /** Advances, then waits for the next step, or stops at the end of the bar. */
    private fun autoStep(runNumber: Int) {
        step(lock(), LiveUpdateModel.AUTO_STEP)
        val live = run
        if (live == null || live.isOver || live.value >= LiveUpdateModel.BAR_END) {
            showAuto(false)
            return
        }
        scheduleAuto(runNumber)
    }

    private fun step(choice: LockChoice, by: Int = LiveUpdateModel.STEP) {
        val live = run ?: return
        if (live.sample == Sample.COUNTDOWN) return
        live.value = LiveUpdateModel.nextValue(live.value, by)
        if (!live.isOver) show(live, LiveUpdateModel.content(live.sample, live.value, choice))
    }

    /** Ends the live update in play and cancels its notification; whether there was one. */
    private fun endRun(): Boolean {
        val live = run ?: return false
        run = null
        live.end()
        if (known.compareAndSet(live.id, NO_ID)) notifications.cancel(live.id)
        return true
    }

    private fun cancelKnown() {
        val id = known.getAndSet(NO_ID)
        if (id != NO_ID) notifications.cancel(id)
    }

    /** Posts [content] now, or keeps it as the latest while a show is in flight. */
    private fun show(live: Run, content: LiveContent) {
        live.pacer.submit(content)?.let { post(live, it) }
    }

    /** Posts, and schedules the answer [LiveUpdateModel.MIN_UPDATE_INTERVAL_MS] later. */
    private fun post(live: Run, content: LiveContent) {
        known.set(live.id)
        val outcome = try {
            posted(live, content)
        } catch (e: RuntimeException) {
            LiveState.Refused(Refusal.FAILED)
        }
        val scheduled = schedule(LiveUpdateModel.MIN_UPDATE_INTERVAL_MS) {
            answered(live, outcome)
        }
        if (!scheduled) answered(live, outcome)
    }

    /**
     * The plugin's show: the channel, `getActiveNotifications()`, then the checks that can refuse,
     * the post, and the promotion read, which every outcome makes, a refusal and a removal too.
     */
    private fun posted(live: Run, content: LiveContent): LiveState {
        notifications.ensureChannel()
        val previous = notifications.active().firstOrNull { it.id == live.id }
        val blocked = blockedBy(live, previous)
        if (blocked == null) postNow(live, content)
        val promotion = LiveUpdateModel.promotionOf(
            previous?.promoted == true,
            platformLevel,
            notifications::canPostPromoted,
        )
        return blocked ?: LiveState.Shown(promotion)
    }

    /** Why the show is not posted, or null when it is. A removed notification is not re-posted. */
    private fun blockedBy(live: Run, previous: ActiveLive?): LiveState? = when {
        live.posted && previous == null -> LiveState.Removed
        !notifications.areEnabled() -> LiveState.Refused(Refusal.NOTIFICATIONS_OFF)
        notifications.channelIsOff() -> LiveState.Refused(Refusal.CHANNEL_OFF)
        else -> null
    }

    private fun postNow(live: Run, content: LiveContent) {
        notifications.post(live.id, LiveUpdateModel.plan(content, platformLevel))
        live.posted = true
        // A close that ran during the post has cancelled before this notification landed.
        if (closed) notifications.cancel(live.id)
    }

    /** The interval passed: the state lands, and the latest waiting show goes. */
    private fun answered(live: Run, outcome: LiveState) {
        // The answer of a show that arrives after its end is dropped.
        if (live.state === LiveState.Ended) return
        live.state = outcome
        if (run === live) showState(LiveUpdateModel.stateText(outcome))
        if (live.isOver) {
            live.pacer.clear()
            stopAuto()
            return
        }
        live.pacer.answered()?.let { post(live, it) }
    }

    private companion object {
        const val NO_ID = 0
    }
}
