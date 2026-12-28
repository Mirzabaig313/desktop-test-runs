package dev.framebind.composetwin

import java.util.concurrent.atomic.AtomicInteger

class LiveFlow(
    private val notifications: LiveNotifications,
    private val platformLevel: Int,
    private val lock: () -> LockChoice,
    private val schedule: (Long, Runnable) -> Boolean,
    private val showState: (String) -> Unit,
    private val showAuto: (Boolean) -> Unit,
) {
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

    private val known = AtomicInteger(NO_ID)

    @Volatile private var closed = false

    private var run: Run? = null
    private var lastId = 0
    private var autoRun = 0

    fun start(sample: Sample, choice: LockChoice) {
        endRun()
        val live = Run(++lastId, sample)
        run = live
        showState(LiveUpdateModel.stateText(LiveState.Starting))
        show(live, LiveUpdateModel.content(sample, 0, choice))
    }

    fun refuse(line: String) {
        endRun()
        stopAuto()
        showState(line)
    }

    fun advance(choice: LockChoice) = step(choice)

    fun end() {
        if (endRun()) showState(LiveUpdateModel.stateText(LiveState.Ended))
        stopAuto()
    }

    fun endAll() {
        cancelKnown()
        run?.let {
            it.end()
            showState(LiveUpdateModel.stateText(LiveState.Ended))
        }
        stopAuto()
    }

    fun close() {
        closed = true
        cancelKnown()
    }

    fun startAuto() {
        autoRun++
        if (run?.isOver != false) {
            showAuto(false)
            return
        }
        scheduleAuto(autoRun)
    }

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

    private fun show(live: Run, content: LiveContent) {
        live.pacer.submit(content)?.let { post(live, it) }
    }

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

    private fun blockedBy(live: Run, previous: ActiveLive?): LiveState? = when {
        live.posted && previous == null -> LiveState.Removed
        !notifications.areEnabled() -> LiveState.Refused(Refusal.NOTIFICATIONS_OFF)
        notifications.channelIsOff() -> LiveState.Refused(Refusal.CHANNEL_OFF)
        else -> null
    }

    private fun postNow(live: Run, content: LiveContent) {
        notifications.post(live.id, LiveUpdateModel.plan(content, platformLevel))
        live.posted = true
        if (closed) notifications.cancel(live.id)
    }

    private fun answered(live: Run, outcome: LiveState) {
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
