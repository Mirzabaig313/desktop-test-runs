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
 * An alarm under 10 s gets no window, and one under 5 s waits 5 s, so a short schedule is
 * [SOON_MS].
 */
internal class ScheduleLab(private val phone: LabPhone) {
    private val context = phone.context

    private fun schedule(id: Int, afterMs: Long): Long {
        val due = System.currentTimeMillis() + afterMs
        phone.make(LabMessages.schedule(id, afterMs, LabNotice("Due $id")))
        return due
    }

    private fun lateOf(id: Int, due: Long, waitMs: Long): Long {
        val left = maxOf(due - System.currentTimeMillis(), 0)
        if (!LabPhone.waitFor(left + waitMs) { phone.held(id) != null }) {
            throw LabFailure("$id did not come in ${waitMs / 1_000} s after its time")
        }
        return phone.awaitHeld(id).postTime - due
    }

    /** Android 11 spaces them 5 s apart. */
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
     * A `clear` as the alarm arrives: with the broadcast sent by the test, so it can be repeated,
     * then once with 24 real alarms.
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
        // Android 11 would delay the next by up to 5 s.
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.R) SystemClock.sleep(SPACING_MS)
        phone.nothingIsLeft()
        return "rounds=$RACES done_before_clear=$before came_before_clear=$came"
    }

    private fun raceOnce(round: Int): Boolean {
        val id = round % NoticeRequests.MAX_NOTIFICATIONS
        phone.make(LabMessages.schedule(id, FAR_MS, LabNotice("Race")))
        val alarm = PendingIntent.getBroadcast(
            context, id, Intent(context, ScheduledReceiver::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
        ) ?: throw LabFailure("round $round: no alarm")
        val ended = CountDownLatch(1)
        // Told when the receiver's thread has finished too.
        alarm.send(
            context, 0, null, { _, _, _, _, _ -> ended.countDown() },
            Handler(Looper.getMainLooper()),
        )
        SystemClock.sleep(Random.nextLong(RACE_PAUSE_MS))
        val isDone = ended.count == 0L
        phone.make(LabMessages.clear())
        check(ended.await(BROADCAST_MS, TimeUnit.MILLISECONDS)) { "round $round: no broadcast" }
        check(LabPhone.waitFor(REMOVED_MS) { phone.held().isEmpty() }) {
            "round $round left ${phone.held().size}"
        }
        return isDone
    }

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

    /** In forced idle. Android 11 allows one such alarm in 9 minutes, so this test goes first. */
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

    private val kept = context.getSharedPreferences("lab", Context.MODE_PRIVATE)

    fun leave(): String {
        kept.edit().putLong(DUE, schedule(1, LEFT_MS)).commit()
        return "after_ms=$LEFT_MS"
    }

    fun came(): String {
        val late = phone.awaitHeld(1).postTime - dueOfLeft()
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "late_ms=$late"
    }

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

        const val KILLED_MS = 9_000L
        const val WINDOW_MS = 12_000L

        const val FAR_MS = 3_600_000L
        const val LEFT_MS = 25_000L
        const val SCHEDULE_WAIT_MS = 20_000L
        const val IDLE_WAIT_MS = 20_000L

        /** Android 11's `ALLOW_WHILE_IDLE_SHORT_TIME`. */
        const val SPACING_MS = 5_000L
        const val RACES = 50
        const val RACE_PAUSE_MS = 12L
        const val BROADCAST_MS = 10_000L
        const val REMOVED_MS = 3_000L
        const val DUE = "due"
    }
}
