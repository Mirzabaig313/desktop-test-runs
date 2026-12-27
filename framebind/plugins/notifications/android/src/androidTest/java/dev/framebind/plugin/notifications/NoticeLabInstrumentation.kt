package dev.framebind.plugin.notifications

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import android.os.SystemClock
import java.util.concurrent.ExecutionException

/**
 * Runs the notifications and the Live Updates plugins over a real Android, with no person and no
 * test library: `am instrument -w -e step <name>`, or every row of [Rows.IN_ONE_RUN] when none is
 * named, which is what Firebase Test Lab runs. The other steps belong to a row that
 * `scripts/lab-notifications.sh` plays from outside: the app is updated or stopped, or the phone
 * restarted, between two of them.
 *
 * It runs in a process of its own ([LabApp] says why), reports through the instrumentation's own
 * bundles and logs nothing: for each row `ok` and the numbers it read, `failed:` with fixed words
 * and numbers, or `skipped:` with the reason. The texts of the notifications are made here.
 */
class NoticeLabInstrumentation : Instrumentation() {
    private var names: List<String> = emptyList()

    /** Main thread. */
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        names = arguments?.getString("step")?.let(::listOf) ?: Rows.IN_ONE_RUN.keys.toList()
        start()
    }

    /** The instrumentation's own thread. */
    override fun onStart() {
        super.onStart()
        val rows = Rows(LabPhone(this))
        val result = Bundle()
        val start = SystemClock.elapsedRealtime()
        var failed = 0
        var skipped = 0
        for ((index, name) in names.withIndex()) {
            tell(START, name, index, "\n${javaClass.name}:")
            val rowStart = SystemClock.elapsedRealtime()
            val said = said { rows.run(name, rowStart - start) }
            val isFailed = said.startsWith(FAILED_WORD)
            val isSkipped = said.startsWith(SKIPPED_WORD)
            if (isFailed) failed++
            if (isSkipped) skipped++
            val seconds = (SystemClock.elapsedRealtime() - rowStart) / 1_000
            result.putString(name, "$said row_s=$seconds")
            // Each row's words at once too, for a run that is cut off.
            val code = if (isFailed) FAILED else if (isSkipped) SKIPPED else PASSED
            tell(code, name, index, " $said")
        }
        runCatching { rows.end(names) }
        result.putString("run_s", "${(SystemClock.elapsedRealtime() - start) / 1_000}")
        result.putString("skipped", "$skipped")
        result.putString("verdict", if (failed == 0) "ok" else "failed")
        finish(Activity.RESULT_OK, result)
    }

    private fun said(row: () -> String): String = try {
        "ok ${row()}"
    } catch (e: Exception) {
        when (val cause = if (e is ExecutionException) e.cause ?: e else e) {
            is LabSkip -> "$SKIPPED_WORD ${cause.message}"
            is LabFailure -> "$FAILED_WORD ${cause.message}"
            // Its text can hold a path or a text: the class says enough.
            else -> "$FAILED_WORD ${cause.javaClass.simpleName}"
        }
    }

    /** The status that `am instrument -r` and Test Lab count as one test. */
    private fun tell(code: Int, name: String, index: Int, stream: String) {
        val status = Bundle()
        status.putString("class", javaClass.name)
        status.putString("test", name)
        status.putInt("numtests", names.size)
        status.putInt("current", index + 1)
        status.putString(REPORT_KEY_STREAMRESULT, stream)
        if (code == FAILED) status.putString("stack", stream.trim())
        sendStatus(code, status)
    }

    private companion object {
        const val FAILED_WORD = "failed:"
        const val SKIPPED_WORD = "skipped:"

        /** The codes of a test's start, pass, failure and skip, as Test Lab reads them. */
        const val START = 1
        const val PASSED = 0
        const val FAILED = -2
        const val SKIPPED = -4
    }
}

/** The rows by name. Each begins with the app in front and nothing shown, and leaves nothing. */
internal class Rows(private val phone: LabPhone) {
    private val shows = ShowLab(phone)
    private val schedules = ScheduleLab(phone)
    private val taps = TapLab(phone)

    /** Runs [name], unless the run, [sinceMs] old, has no time left for its longest. */
    fun run(name: String, sinceMs: Long): String {
        val longestMs = (IN_ONE_RUN[name] ?: 0) * 1_000L
        if (sinceMs + longestMs > RUN_MS) throw LabSkip("no time left in this run")
        if (name == "came") return schedules.came().also { putBack() }
        if (name == "nothing-came") return schedules.nothingCame()
        phone.open()
        phone.make(LabMessages.clear())
        phone.awaitNone()
        // The schedule has to outlive this run.
        if (name == "leave") return schedules.leave()
        val said = try {
            rowOf(name)
        } catch (e: Exception) {
            // The row's own failure is the one to tell.
            runCatching(::putBack)
            throw e
        }
        putBack()
        return said
    }

    /** The end of a run of [names]. One that [ScheduleLab.leave] began has more to come. */
    fun end(names: List<String>) {
        if ("leave" !in names) phone.leaveAsItWas()
    }

    private fun rowOf(name: String): String = when (name) {
        "show" -> shows.show()
        "look" -> shows.look()
        "idle" -> schedules.idle()
        "taps" -> taps.taps()
        "clears" -> shows.clears()
        "late" -> shows.late()
        "killed" -> schedules.killed()
        "schedule" -> schedules.schedule()
        "race" -> schedules.race()
        "snooze" -> shows.snooze()
        "live" -> shows.live()
        "texts" -> taps.texts()
        else -> throw LabFailure("no such step")
    }

    /** What a row that failed halfway may have left: its alarms, then all that shows. */
    private fun putBack() {
        try {
            phone.open()
            phone.send(LabMessages.clear(), LabMessages.liveEndAll(), waitMs = LabPhone.ANSWER_MS)
        } finally {
            phone.manager.cancelAll()
        }
    }

    companion object {
        /** What one run can do with nobody to help, in this order, each with its longest time. */
        val IN_ONE_RUN = linkedMapOf(
            "show" to 20, "idle" to 65, "look" to 15, "taps" to 40, "clears" to 50, "late" to 45,
            "texts" to 40, "killed" to 35, "schedule" to 45, "race" to 45, "snooze" to 45,
            "live" to 25,
        )

        /** Test Lab is asked for 6 minutes; a run without a step stays under 4. */
        private const val RUN_MS = 240_000L
    }
}
