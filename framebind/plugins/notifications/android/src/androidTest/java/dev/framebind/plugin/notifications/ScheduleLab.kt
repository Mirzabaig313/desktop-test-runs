package dev.framebind.plugin.notifications

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.random.Random

/**
 * The rows about scheduled notifications. An alarm under 10 s has no window on any Android read
 * here, and one under 5 s waits for 5 s, so a short schedule is [SOON_MS]. How late one is comes
 * from the time the system noted for its post.
 */
internal class ScheduleLab(private val phone: LabPhone) {
    private val context = phone.context

    /** Schedules [id]; the wall clock's time at which it is due. */
    private fun schedule(id: Int, afterMs: Long): Long {
        val due = System.currentTimeMillis() + afterMs
        phone.make(LabMessages.schedule(id, afterMs, LabNotice("Due $id")))
        return due
    }

    /** Waits for [id], which was due at [due]; how many ms late it was posted. */
    private fun lateOf(id: Int, due: Long, waitMs: Long): Long {
        val left = maxOf(due - System.currentTimeMillis(), 0)
        if (!LabPhone.waitFor(left + waitMs) { phone.held(id) != null }) {
            throw LabFailure("$id did not come in ${waitMs / 1_000} s after its time")
        }
        return phone.awaitHeld(id).postTime - due
    }

    /**
     * One that is cleared before its time does not come. Two of one time, and one of 12 s, whose
     * window Android may make 9 s long, do. On Android 11 each waits 5 s for the one before it.
     */
    fun schedule(): String {
        val cleared = schedule(4, SOON_MS)
        phone.make(LabMessages.clear())
        val due = listOf(1 to SOON_MS, 2 to SOON_MS, 3 to WINDOW_MS)
            .map { (id, afterMs) -> id to schedule(id, afterMs) }
        check(phone.ids().isEmpty()) { "one shows before its time" }
        val late = due.map { (id, at) -> lateOf(id, at, SCHEDULE_WAIT_MS) }
        SystemClock.sleep(LabPhone.LATER_MS)
        check(System.currentTimeMillis() > cleared + LabPhone.LATER_MS) { "looked too early" }
        phone.awaitIds(1, 2, 3)
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "late_ms=${late.joinToString("/")}"
    }

    /**
     * A `clear` as the alarm comes. The alarm's own broadcast is sent by the row, so that it can
     * happen many times; then once by the phone's alarms, 24 at one time.
     */
    fun race(): String {
        var before = 0
        for (round in 1..RACES) if (raceOnce(round)) before++
        val all = 0 until NoticeRequests.MAX_NOTIFICATIONS
        val due = all.map { schedule(it, SOON_MS) }.last()
        val left = maxOf(due - System.currentTimeMillis(), 0)
        LabPhone.waitFor(left + SCHEDULE_WAIT_MS) { phone.ids().isNotEmpty() }
        val came = phone.ids().size
        phone.make(LabMessages.clear())
        check(came > 0) { "none of ${all.count()} came" }
        // The next one of Android 11 would come within 5 s.
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.R) SystemClock.sleep(SPACING_MS)
        phone.nothingIsLeft()
        return "rounds=$RACES done_before_clear=$before came_before_clear=$came"
    }

    /** True when the broadcast had ended before the `clear` was sent. */
    private fun raceOnce(round: Int): Boolean {
        val id = round % NoticeRequests.MAX_NOTIFICATIONS
        phone.make(LabMessages.schedule(id, FAR_MS, LabNotice("Race")))
        val alarm = PendingIntent.getBroadcast(
            context, id, Intent(context, ScheduledReceiver::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
        ) ?: throw LabFailure("round $round: no alarm")
        val ended = CountDownLatch(1)
        // Told when the receiver has finished, its thread too.
        alarm.send(
            context, 0, null, { _, _, _, _, _ -> ended.countDown() },
            Handler(Looper.getMainLooper()),
        )
        SystemClock.sleep(Random.nextLong(RACE_PAUSE_MS))
        val isDone = ended.count == 0L
        phone.make(LabMessages.clear())
        check(ended.await(BROADCAST_MS, TimeUnit.MILLISECONDS)) { "round $round: no broadcast" }
        // The post and its removal pass through the system in their order.
        check(LabPhone.waitFor(REMOVED_MS) { phone.held().isEmpty() }) {
            "round $round left ${phone.held().size}"
        }
        return isDone
    }

    /**
     * The app's process ends between the schedule and its time. One that was cleared before does
     * not come, and the one that comes starts no activity.
     */
    fun killed(): String {
        schedule(2, SOON_MS)
        phone.make(LabMessages.clear())
        val due = schedule(1, KILLED_MS)
        val pid = phone.end()
        if (System.currentTimeMillis() >= due) throw LabSkip("the app ended too late")
        val late = lateOf(1, due, SCHEDULE_WAIT_MS)
        SystemClock.sleep(LabPhone.LATER_MS)
        phone.awaitIds(1)
        val state = phone.state()
        check(state.pid != pid) { "the process is the old one" }
        check(state.creations == 0) { "the alarm started ${state.creations} activities" }
        phone.open()
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "late_ms=$late"
    }

    /**
     * In forced idle. One that comes only after the idle has `held=1`. Android 11 lets one alarm
     * of an app through in 9 minutes, so this row goes before the others.
     */
    fun idle(): String {
        var isEnabledHere = false
        val said: String
        try {
            if (!isForcedIdle()) {
                phone.shell("dumpsys deviceidle enable deep")
                isEnabledHere = true
                if (!isForcedIdle()) throw LabSkip("the phone does not idle")
            }
            val due = schedule(1, SOON_MS)
            val isThere = LabPhone.waitFor(SOON_MS + IDLE_WAIT_MS) { phone.held(1) != null }
            if (!isThere) phone.shell("dumpsys deviceidle unforce")
            said = "late_ms=${lateOf(1, due, SCHEDULE_WAIT_MS)} held=${if (isThere) 0 else 1}"
        } finally {
            phone.shell("dumpsys deviceidle unforce")
            if (isEnabledHere) phone.shell("dumpsys deviceidle disable deep")
        }
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return said
    }

    private fun isForcedIdle() =
        "Now forced in to deep idle" in phone.shell("dumpsys deviceidle force-idle")

    // What scripts/lab-notifications.sh plays, with something of its own between two runs.

    private val kept = context.getSharedPreferences("lab", Context.MODE_PRIVATE)

    /** Leaves one schedule for a later run. */
    fun leave(): String {
        kept.edit().putLong(DUE, schedule(1, LEFT_MS)).commit()
        return "after_ms=$LEFT_MS"
    }

    /** The one that [leave] left has come, in a run that begins after its time. */
    fun came(): String {
        val late = phone.awaitHeld(1).postTime - dueOfLeft()
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "late_ms=$late"
    }

    /** It has not, and nothing else has. */
    fun nothingCame(): String {
        val since = System.currentTimeMillis() - dueOfLeft()
        check(phone.ids().isEmpty()) { "${phone.ids().size} came" }
        return "looked_ms_after=$since"
    }

    private fun dueOfLeft(): Long {
        val due = kept.getLong(DUE, 0)
        check(due in 1..System.currentTimeMillis()) { "looked before its time" }
        return due
    }

    private companion object {
        const val SOON_MS = 6_000L

        /** Time enough to end the app, and still with no window. */
        const val KILLED_MS = 9_000L
        const val WINDOW_MS = 12_000L

        /** Far enough that the phone's own alarm never comes in a round. */
        const val FAR_MS = 3_600_000L
        const val LEFT_MS = 25_000L
        const val SCHEDULE_WAIT_MS = 20_000L
        const val IDLE_WAIT_MS = 20_000L

        /** Android 11's pause between two alarms of an app (`ALLOW_WHILE_IDLE_SHORT_TIME`). */
        const val SPACING_MS = 5_000L
        const val RACES = 50
        const val RACE_PAUSE_MS = 12L
        const val BROADCAST_MS = 10_000L
        const val REMOVED_MS = 3_000L
        const val DUE = "due"
    }
}
