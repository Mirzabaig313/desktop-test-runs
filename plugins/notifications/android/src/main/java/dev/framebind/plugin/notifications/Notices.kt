package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.FirstFailure
import dev.framebind.host.plugin.NoRoomException
import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.RemovalDebts
import dev.framebind.host.plugin.RemovalRetry

/**
 * The app's 24 notifications, on screen and scheduled: what each call has Android do, and in which
 * order. One for the process ([AndroidNotices]), since the plugin, a plugin of a second activity
 * and [ScheduledReceiver] work on the same ones.
 *
 * **Nothing stays after a removal.** What has to go is noted as owed before anything is tried. An
 * id that waits in an alarm loses its mark at that moment ([ScheduleMarks]), so an alarm that fires
 * during the removal shows nothing. What is on screen is [removals]' part; an alarm's removal is
 * paid once its `cancel` returned and the marks are saved. What throws or hangs stays owed and
 * stops no other id, and a [RemovalRetry] tries it again while the process lives.
 *
 * No lock is held over a call to Android. [retry] is made over this object; tests give it another
 * timer.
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
    /** The ids whose alarm has to go. */
    private val alarmDebts = RemovalDebts()

    private val retry = retry(this)

    fun areEnabled(): Boolean = poster.areEnabled()

    /** Whether a removal is not made. */
    fun isOwed(): Boolean = removals.isOwed() || alarmDebts.isOwed()

    /** How many removals were ever owed. */
    fun noted(): Long = removals.noted() + alarmDebts.noted()

    /**
     * Not on the main thread. Takes away at once what [id] has scheduled, whether or not the post
     * is refused, and posts [plan] in the place of what is on screen once the app's gate lets it
     * through ([dev.framebind.host.plugin.PostGate]): in this call, or up to 1.5 s later on the
     * gate's thread. A schedule of the id that comes meanwhile stays.
     *
     * [answer] is called once, on the thread that posts, with the outcome's byte, or with what the
     * post threw; only then is what this call itself throws for the caller. A `remove` or a `clear`
     * that comes before the post drops it, and the outcome is "done": that is what the app asked
     * for last.
     *
     * [isOver] says whether the call has nobody left to answer. Then nothing is posted, so nothing
     * newer is taken away; and when it became so during the post, the post goes again.
     */
    fun show(
        id: Int,
        plan: PostPlan,
        isOver: () -> Boolean,
        answer: (outcome: Int, failure: RuntimeException?) -> Unit,
    ) = following {
        // A newer activity's schedule is left alone.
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

    /** Has the turn of [id]. */
    private fun postNow(id: Int, plan: PostPlan): Int {
        if (!poster.hasRoomFor(id)) throw NoRoomException()
        poster.post(id, plan)
        return NoticeWire.OUTCOME_DONE
    }

    /** After a post. What fails stays owed, and the retry makes it. */
    private fun takeAwayIfOwed(id: Int, isWanted: () -> Boolean) {
        try {
            following { if (removals.owes(id) && isWanted()) settle(listOf(id)) }
        } catch (e: RuntimeException) {
            return
        }
    }

    /**
     * Not on the main thread. Has [plan] posted under [id] in [afterMs], in the place of what the
     * id has scheduled; what it has on screen stays. The alarm carries [message], the message of a
     * show. Returns the outcome's byte; one that is refused leaves the older schedule. [isOver] as
     * for [show].
     */
    fun schedule(
        id: Int,
        afterMs: Long,
        plan: PostPlan,
        message: ByteArray,
        isOver: () -> Boolean,
    ): Int = following {
        // A removal that is made later would take away what this schedule shows. One of an alarm is
        // made below.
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

    /** Has the turn of [id]. One that fails halfway shows nothing, and its alarm stays owed. */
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
     * Not on the main thread. Takes away whatever [ids] have on screen and scheduled. The first
     * failure is thrown at the end; what failed stays owed. The retry is set before the first try,
     * for one that hangs.
     */
    fun remove(ids: List<Int>) = following {
        val failures = FirstFailure()
        failures.during { owe(ids) }
        failures.during { settle(ids) }
        failures.rethrow()
    }

    /**
     * Any thread. Notes that whatever [ids] have on screen and scheduled has to go, and sets the
     * retry. From now on no alarm of theirs shows anything.
     */
    fun owe(ids: List<Int>) {
        removals.owe(ids)
        alarmDebts.owe(ids)
        retry.follow()
        // Last: it reads a file, and what it throws must leave the debts and the retry.
        marks.revoke(ids)
    }

    private fun oweAlarms(ids: List<Int>) {
        alarmDebts.owe(ids)
        marks.revoke(ids)
    }

    /** Not on the main thread. Makes every removal that is owed. */
    fun settleOwed() = settle((alarmDebts.ids() + removals.owed()).distinct())

    /** What is scheduled goes before what is on screen, each in the turn of its id. */
    private fun settle(ids: List<Int>) {
        val unscheduled = HashMap<Int, Long>()
        removals.settle(
            ids,
            beforeEach = { id ->
                alarmDebts.of(id)?.let {
                    // Again, for a debt whose own revoke threw.
                    try {
                        marks.revoke(listOf(id))
                    } finally {
                        alarms.cancel(id)
                    }
                    unscheduled[id] = it
                }
            },
            atTheEnd = {
                // The marks have to be off the disk: a new process reads them there.
                if (unscheduled.isNotEmpty()) check(marks.save()) { NOT_SAVED }
                unscheduled.forEach(alarmDebts::pay)
            },
        )
    }

    /**
     * Main thread, as the activity ends. Has Android cancel once more everything that is owed, what
     * is on screen first, and waits for no other thread: a clear that hangs forgot nothing. What
     * fails stays owed, and the retry goes on without the activity. The first failure is thrown at
     * the end.
     */
    fun cancelOwed() {
        val failures = FirstFailure()
        failures.during(removals::cancelOwed)
        for (id in alarmDebts.ids()) failures.during { alarms.cancel(id) }
        failures.rethrow()
    }

    /**
     * Not on the main thread, for [ScheduledReceiver]. An alarm fired with [mark] and [message],
     * which is read as strictly as a message of the app's and zero-filled. It posts when its mark
     * still counts for its id and the app's notifications and the channel are on. It waits for its
     * turn: a removal, a show or a newer schedule that was at work on the id has then taken the
     * mark away, and anything else leaves it. A removal that came during the post is owed, and
     * takes the notification away again. Alarms that fire together go through the app's gate too.
     *
     * Nobody is there to be told of a failure, so a post that Android refuses, or has no room for,
     * is dropped. [ended] is called once, when nothing is left to do: here, or on the gate's
     * thread.
     */
    fun alarmFired(mark: Long, message: ByteArray, ended: () -> Unit) {
        val request = scheduled(message) ?: return ended()
        val id = request.id
        val plan = PostPlan.of(request.notice)
        try {
            // Not as a replacement: a removal that is owed by now was asked for after this
            // schedule, and has to take this one away too.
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

    /** What an alarm carries, or null when it does not read. [message] is zero-filled. */
    private fun scheduled(message: ByteArray): ShowRequest? = try {
        NoticeRequests.readShow(message)
    } catch (e: DecodeException) {
        null
    } catch (e: RequestRefusal) {
        null
    } finally {
        message.fill(0)
    }

    /** Has the turn of [id]. Takes away its alarm; one that throws lets nothing be posted. */
    private fun unschedule(id: Int) {
        oweAlarms(listOf(id))
        val debt = alarmDebts.of(id)
        alarms.cancel(id)
        // The disk's part can wait for a retry: no alarm is left, and the mark counts no more.
        if (marks.save()) alarmDebts.pay(id, debt)
    }

    /** Makes the channel of [plan]; the outcome's byte when the user turned it or the app off. */
    private fun refusal(plan: PostPlan): Int? {
        poster.ensureChannel(plan)
        return when {
            !poster.areEnabled() -> NoticeWire.OUTCOME_NOTIFICATIONS_OFF
            poster.channelIsOff(plan.channelId) -> NoticeWire.OUTCOME_CHANNEL_OFF
            else -> null
        }
    }

    /** Runs [work], then sets or drops the retry by what is owed after it. */
    private fun <T> following(work: () -> T): T =
        try {
            work()
        } finally {
            retry.follow()
        }

    companion object {
        /** The name of the thread that makes one try at what is owed. */
        const val RETRY_THREAD = "framebind-notice-removal"

        private const val NOT_SAVED = "the schedules could not be written to the disk"
    }
}
