package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.FirstFailure
import dev.framebind.host.plugin.NoRoomException
import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.RemovalDebts
import dev.framebind.host.plugin.RemovalRetry

/**
 * The app's 24 notifications, shown and scheduled. One per process, shared by all plugins and
 * [ScheduledReceiver].
 *
 * A removal is recorded as owed before anything is tried. A scheduled id loses its mark
 * ([ScheduleMarks]) at once, so an alarm firing meanwhile shows nothing. What throws or hangs stays
 * owed, blocks no other id and is retried while the process lives. No lock is held over a call to
 * Android.
 */
internal class Notices(
    private val poster: Poster,
    private val alarms: Alarms,
    private val marks: ScheduleMarks,
    private val removals: NotificationRemovals = NotificationRemovals(poster),
    retry: (Notices) -> RemovalRetry = {
        RemovalRetry(RETRY_THREAD, it::isOwed, it::noted, it::settleOwed)
    },
) {
    private val alarmDebts = RemovalDebts()

    private val retry = retry(this)

    fun areEnabled(): Boolean = poster.areEnabled()

    fun isOwed(): Boolean = removals.isOwed() || alarmDebts.isOwed()

    fun noted(): Long = removals.noted() + alarmDebts.noted()

    /**
     * Not on the main thread. Cancels [id]'s schedule and posts [plan] when the app's gate allows:
     * now, or up to 1.5 s later on the gate's thread. [answer] is called once with the outcome or
     * what the post threw. A `remove` or `clear` before the post drops it, with outcome "done".
     * Nothing is posted once [isOver]; if that happens during the post, the post goes again.
     */
    fun show(
        id: Int,
        plan: PostPlan,
        isOver: () -> Boolean,
        answer: (outcome: Int, failure: RuntimeException?) -> Unit,
    ) = following {
        // Leaves a newer activity's schedule alone.
        removals.inTurn(id) { if (!isOver()) unschedule(id) }
        var outcome = NoticeWire.OUTCOME_DONE
        removals.post(id, isOver, post = {
            outcome = refusal(plan) ?: postNow(id, plan)
            outcome == NoticeWire.OUTCOME_DONE
        }) { failure ->
            try {
                takeAwayIfOwed(id, isOver)
            } finally {
                answer(outcome, failure)
            }
        }
    }

    private fun postNow(id: Int, plan: PostPlan): Int {
        if (!poster.hasRoomFor(id)) throw NoRoomException()
        poster.post(id, plan)
        return NoticeWire.OUTCOME_DONE
    }

    private fun takeAwayIfOwed(id: Int, isWanted: () -> Boolean) {
        try {
            following { if (removals.owes(id) && isWanted()) settle(listOf(id)) }
        } catch (e: RuntimeException) {
            return
        }
    }

    /**
     * Not on the main thread. Schedules [plan] in place of the id's schedule; what is on screen
     * stays. [message] is the show message the alarm carries. A refused one keeps the old schedule.
     */
    fun schedule(
        id: Int,
        afterMs: Long,
        plan: PostPlan,
        message: ByteArray,
        isOver: () -> Boolean,
    ): Int = following {
        // A pending removal would take away what this schedule shows.
        if (removals.owes(id)) settle(listOf(id))
        val refusal = refusal(plan)
        if (refusal != null) return@following refusal
        removals.inTurn(id) {
            setAlarm(id, afterMs, message)
            if (isOver()) oweAlarms(listOf(id))
        }
        if (alarmDebts.of(id) != null && isOver()) settle(listOf(id))
        NoticeWire.OUTCOME_DONE
    }

    /** If it fails halfway nothing shows and the alarm stays owed. */
    private fun setAlarm(id: Int, afterMs: Long, message: ByteArray) {
        oweAlarms(listOf(id))
        val debt = alarmDebts.of(id)
        alarms.cancel(id)
        val mark = marks.renew(id)
        try {
            check(marks.save()) { NOT_SAVED }
            alarms.set(id, mark, afterMs, message)
        } catch (e: RuntimeException) {
            marks.revoke(listOf(id))
            throw e
        }
        alarmDebts.pay(id, debt)
    }

    /**
     * Not on the main thread. The retry is scheduled first, in case the first try hangs. Throws the
     * first failure; what failed stays owed.
     */
    fun remove(ids: List<Int>) = following {
        val failures = FirstFailure()
        failures.during { owe(ids) }
        failures.during { settle(ids) }
        failures.rethrow()
    }

    /** From here on no alarm of these ids shows anything. */
    fun owe(ids: List<Int>) {
        removals.owe(ids)
        alarmDebts.owe(ids)
        retry.follow()
        // Last: it reads a file, and a throw must leave the debts recorded and the retry set.
        marks.revoke(ids)
    }

    private fun oweAlarms(ids: List<Int>) {
        alarmDebts.owe(ids)
        marks.revoke(ids)
    }

    fun settleOwed() = settle((alarmDebts.ids() + removals.owed()).distinct())

    /** Alarms first, then what is on screen. */
    private fun settle(ids: List<Int>) {
        val unscheduled = HashMap<Int, Long>()
        removals.settle(
            ids,
            beforeEach = { id ->
                alarmDebts.of(id)?.let {
                    // In case the first revoke threw.
                    try {
                        marks.revoke(listOf(id))
                    } finally {
                        alarms.cancel(id)
                    }
                    unscheduled[id] = it
                }
            },
            atTheEnd = {
                // A new process reads the marks from disk.
                if (unscheduled.isNotEmpty()) check(marks.save()) { NOT_SAVED }
                unscheduled.forEach(alarmDebts::pay)
            },
        )
    }

    /**
     * Main thread, at activity end. Cancels what is owed again, on-screen first, without waiting.
     * Failures stay owed for the retry. Throws the first.
     */
    fun cancelOwed() {
        val failures = FirstFailure()
        failures.during(removals::cancelOwed)
        for (id in alarmDebts.ids()) failures.during { alarms.cancel(id) }
        failures.rethrow()
    }

    /**
     * Not on the main thread. An alarm fired: [message] is read as strictly as an app's and
     * zero-filled. It posts only if [mark] is still current and notifications are on. A post
     * Android refuses is dropped, as nobody is there to tell. [ended] is called once when done.
     */
    fun alarmFired(mark: Long, message: ByteArray, ended: () -> Unit) {
        val request = scheduled(message) ?: return ended()
        val id = request.id
        val plan = PostPlan.of(request.notice)
        try {
            // Not as a replacement: a removal owed by now came after this schedule and must remove
            // it too.
            removals.post(id, replaces = false, post = {
                val isWanted = marks.isCurrent(id, mark) && refusal(plan) == null
                if (isWanted) postNow(id, plan)
                isWanted
            }) {
                try {
                    takeAwayIfOwed(id) { true }
                } finally {
                    ended()
                }
            }
        } catch (e: IllegalStateException) {
            // Too many posts wait.
            ended()
        }
    }

    /** [message] is zero-filled. */
    private fun scheduled(message: ByteArray): ShowRequest? = try {
        NoticeRequests.readShow(message)
    } catch (e: DecodeException) {
        null
    } catch (e: RequestRefusal) {
        null
    } finally {
        message.fill(0)
    }

    /** If the cancel throws, nothing is posted. */
    private fun unschedule(id: Int) {
        oweAlarms(listOf(id))
        val debt = alarmDebts.of(id)
        alarms.cancel(id)
        // Saving can wait: the alarm is gone and the mark is void.
        if (marks.save()) alarmDebts.pay(id, debt)
    }

    private fun refusal(plan: PostPlan): Int? {
        poster.ensureChannel(plan)
        return when {
            !poster.areEnabled() -> NoticeWire.OUTCOME_NOTIFICATIONS_OFF
            poster.channelIsOff(plan.channelId) -> NoticeWire.OUTCOME_CHANNEL_OFF
            else -> null
        }
    }

    private fun <T> following(work: () -> T): T =
        try {
            work()
        } finally {
            retry.follow()
        }

    companion object {
        const val RETRY_THREAD = "framebind-notice-removal"

        private const val NOT_SAVED = "the schedules could not be written to the disk"
    }
}
