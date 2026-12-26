package dev.framebind.lab.energy

import android.app.Instrumentation
import android.graphics.PointF
import android.os.SystemClock
import android.os.Trace
import kotlin.math.abs

/**
 * Probe 12: the Live Updates measure (design section 12), built on probe 10's answer
 * for what a Test Lab Pixel's user build puts in a trace. Two arms, the gallery (its Plugins page)
 * and the Compose twin (`open` extra `live-update`), release builds. The first arm compiles both
 * apps (`cmd package compile -m speed -f`, as the arm probes do, so neither app's JIT warm-up is
 * in the timing). Each arm: grant the notification permission where it is lacking, open the page,
 * and run one unmeasured round with accessibility on, which finds where Start and Advance are
 * when each is tapped. Then accessibility goes off, as in a measured window of the arm probes
 * (the app answers no accessibility queries during a round), and [ROUNDS] rounds run. A round is
 * its own Perfetto trace ([startTrace]; scheduling, binder, the `aidl` slices, the process
 * list): Start, [POST_WAIT_MS] later Advance (the plugin's pacing is one second, so neither tap
 * waits on it), [AFTER_ADVANCE_MS] more, stop. Each tap is preceded by a marker the test writes
 * with `android.os.Trace` (a slice of this process, named in the config's `atrace_apps`) and by the
 * test's own `elapsedRealtimeNanos` stamp, kept in the arm's meta file. The click fires on the up
 * event, 50 ms after the down event `ProbeInput.tap` sends right after the marker; both apps get
 * the same hold. Starting a new live update replaces the one the round before left running, in
 * both apps (the gallery ends it before it starts, the twin's `endRun` does the same), so no round
 * taps End; the end of that update is inside Start's window, in both apps. After the last round
 * accessibility goes on and Start and Advance are found again (`start_moved`, `advance_moved`).
 * `scripts/lab-energy-live-report.ts` reads the traces. An arm that would start a round after
 * [MAX_TEST_MS] stops there, so [cleanup] runs inside Test Lab's 15 minutes. The log lines hold
 * fixed words and numbers only.
 */
internal class ProbeTwelve(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
    private val automation: AutomationSwitch,
) {
    private val page = LiveUpdatePage(instrumentation, shell, automation, OUTPUT_DIR)
    private val startedAtMs = SystemClock.elapsedRealtime()

    /** The packages the probe granted the permission to: [cleanup] revokes exactly these. */
    private val grantedByProbe = mutableSetOf<String>()

    /** The prefix of the round trace that is running, so [cleanup] ends it when a round threw. */
    private var runningTrace: String? = null

    private var compiled = false

    /** The two arms. */
    fun cases(): List<ProbeCase> = listOf(
        ProbeCase("p12a1", "armGallery") { runArm(1, GALLERY_APP) },
        ProbeCase("p12a2", "armCompose") { runArm(2, COMPOSE_APP) },
    )

    /**
     * Runs after the arms, also after one threw: ends a trace that is still running, stops the
     * apps, revokes the permission where the probe granted it, and clears the lab property.
     */
    fun cleanup(): String {
        val log = StringBuilder()
        runningTrace?.let { log.appendLine(stopTrace(it)) }
        stopAllApps()
        for (packageName in grantedByProbe) log.appendLine(page.revoke(packageName))
        log.appendLine(notificationRecordsAfterCleanup())
        log.appendLine(setProperty("99", ""))
        return log.toString()
    }

    private fun runArm(number: Int, app: LiveUpdateApp): String {
        val prefix = "arm-" + number.toString().padStart(2, '0')
        val log = StringBuilder()
        val meta = mutableListOf("arm=$number", "label=${app.label}", "package=${app.packageName}")
        var completed = false
        try {
            automation.withAccessibility()
            if (pastDeadline()) {
                meta.add("deadline_reached=1")
                log.appendLine("arm_skipped=1 deadline_reached=1")
            } else {
                runPreparedArm(app, prefix, log, meta)
            }
            completed = true
        } finally {
            // Also after an arm threw: the round traces it left are listed by the report.
            meta.add("completed=${flag(completed)}")
            shell.writeText(OUTPUT_DIR, "$prefix-meta.txt", meta.joinToString("\n"))
        }
        return log.toString()
    }

    private fun runPreparedArm(
        app: LiveUpdateApp,
        prefix: String,
        log: StringBuilder,
        meta: MutableList<String>,
    ) {
        if (!compiled) {
            compiled = true
            log.appendLine(compileApps())
        }
        val held = prepareApp(app, prefix, log, meta)
        val buttons = if (held) openAndRehearse(app, prefix, log, meta) else null
        if (buttons == null) {
            log.appendLine("arm_skipped=1")
        } else {
            runRounds(app, prefix, buttons, log, meta)
        }
    }

    /** True after [MAX_TEST_MS]: no new arm or round starts, so [cleanup] still runs. */
    private fun pastDeadline() = SystemClock.elapsedRealtime() - startedAtMs > MAX_TEST_MS

    /**
     * Compiles both apps the way `compare.sh` and the arm probes do; one line per app goes to
     * `00-compile.txt` (`<package>=<status>`). A failed compile is recorded and the run goes on.
     */
    private fun compileApps(): String {
        val lines = listOf(GALLERY, COMPOSE).map { packageName ->
            val output = shell.runPlain("cmd package compile -m speed -f $packageName")
            "$packageName=${if (output.trimStart().startsWith("Success")) 0 else 1}"
        }
        shell.writeText(OUTPUT_DIR, "00-compile.txt", lines.joinToString("\n"))
        return "compile_apps=${lines.size} compile_failed=${lines.count { !it.endsWith("=0") }}"
    }

    /** Grants the permission when it is missing and stops the apps; true when it is held. */
    private fun prepareApp(
        app: LiveUpdateApp,
        prefix: String,
        log: StringBuilder,
        meta: MutableList<String>,
    ): Boolean {
        val had = page.hasPermission(app.packageName)
        var held = had
        if (!had) {
            grantedByProbe.add(app.packageName)
            held = page.grant(app.packageName, prefix)
        }
        meta.add("permission_before=${flag(had)}")
        meta.add("permission_held=${flag(held)}")
        log.appendLine("permission_before=${flag(had)} permission_held=${flag(held)}")
        stopAllApps()
        log.appendLine(setProperty(prefix, app.property))
        return held
    }

    /**
     * Opens the page and runs one Start and one Advance with accessibility on and no trace. It
     * finds Start where a round taps it (after an Advance) and Advance where a round taps it (after
     * a Start), which the layout may not keep. Null when a button was not found.
     */
    private fun openAndRehearse(
        app: LiveUpdateApp,
        prefix: String,
        log: StringBuilder,
        meta: MutableList<String>,
    ): LiveUpdateButtons? {
        if (!page.open(app, prefix, log)) return null
        val first = page.bringButtonsIntoView(log, ::pastDeadline)
        val input = page.newInput()
        val advance = first?.let {
            input.tap(it.start)
            Thread.sleep(POST_WAIT_MS)
            page.findAdvance()
        }
        val start = advance?.let {
            input.tap(it)
            Thread.sleep(AFTER_ADVANCE_MS)
            page.findStart()
        }
        val rehearsed = "rehearsal_ok=${flag(start != null)}"
        log.appendLine(rehearsed)
        meta.add(rehearsed)
        log.appendLine(recordNotifications(prefix, app, "rehearsal"))
        return if (first != null && advance != null && start != null) {
            LiveUpdateButtons(start, advance)
        } else {
            null
        }
    }

    /** Accessibility off, then [ROUNDS] rounds, then the service's records for the app. */
    private fun runRounds(
        app: LiveUpdateApp,
        prefix: String,
        buttons: LiveUpdateButtons,
        log: StringBuilder,
        meta: MutableList<String>,
    ) {
        log.appendLine("accessibility_off_ok=${flag(automation.withoutAccessibility())}")
        Thread.sleep(A11Y_SETTLE_MS)
        val input = page.newInput()
        var done = 0
        try {
            while (done < ROUNDS && !pastDeadline()) {
                oneRound(app, prefix, done + 1, buttons, input, log, meta)
                done++
            }
        } finally {
            meta.add("rounds_done=$done")
            if (done < ROUNDS) meta.add("deadline_reached=${flag(pastDeadline())}")
        }
        log.appendLine("rounds_done=$done")
        log.appendLine(checkButtonsAfterRounds(buttons, meta))
        log.appendLine(recordNotifications(prefix, app, "last"))
    }

    /**
     * Turns accessibility on and finds Start and Advance again: the rounds tapped the positions
     * the rehearsal found, so this says whether the layout kept them. The meta file gets
     * `start_moved` and `advance_moved` (1 also when the button is not found any more).
     */
    private fun checkButtonsAfterRounds(
        buttons: LiveUpdateButtons,
        meta: MutableList<String>,
    ): String {
        automation.withAccessibility()
        Thread.sleep(A11Y_SETTLE_MS)
        val start = page.findStart()
        val advance = page.findAdvance()
        val startMoved = flag(start == null || moved(start, buttons.start))
        val advanceMoved = flag(advance == null || moved(advance, buttons.advance))
        meta.add("start_moved=$startMoved")
        meta.add("advance_moved=$advanceMoved")
        return "start_moved=$startMoved advance_moved=$advanceMoved"
    }

    private fun moved(now: PointF, before: PointF) =
        abs(now.x - before.x) > MOVED_PX || abs(now.y - before.y) > MOVED_PX

    /** One round, in a trace of its own; the trace is stopped in a `finally`. */
    private fun oneRound(
        app: LiveUpdateApp,
        prefix: String,
        number: Int,
        buttons: LiveUpdateButtons,
        input: ProbeInput,
        log: StringBuilder,
        meta: MutableList<String>,
    ) {
        val round = "$prefix-r" + number.toString().padStart(2, '0')
        val key = "r" + number.toString().padStart(2, '0')
        log.appendLine(startTrace(round, app))
        runningTrace = round
        try {
            val enabled = flag(Trace.isEnabled())
            val start = tapWithMarker(MARKER_START, buttons.start, input, "${key}_start_ns", meta)
            Thread.sleep(POST_WAIT_MS)
            val advance =
                tapWithMarker(MARKER_ADVANCE, buttons.advance, input, "${key}_advance_ns", meta)
            Thread.sleep(AFTER_ADVANCE_MS)
            log.appendLine(
                "round=$number marker_enabled=$enabled tap_start_accepted=${start.accepted} " +
                    "tap_advance_accepted=${advance.accepted}",
            )
        } finally {
            log.appendLine(stopTrace(round))
        }
    }

    /**
     * Writes the marker (a slice that opens and closes at once, so the trace holds its time), then
     * injects the tap; the test's own clock stamp before the marker goes to the meta file under
     * [stampKey], after the tap, so no work sits between the marker and the tap.
     */
    private fun tapWithMarker(
        marker: String,
        at: PointF,
        input: ProbeInput,
        stampKey: String,
        meta: MutableList<String>,
    ): ProbeInput.Counts {
        val stamp = SystemClock.elapsedRealtimeNanos()
        Trace.beginSection(marker)
        Trace.endSection()
        val counts = input.tap(at)
        meta.add("$stampKey=$stamp")
        return counts
    }

    private fun startTrace(round: String, app: LiveUpdateApp): String {
        val vars = mapOf(
            "PREFIX" to round,
            "PKG" to app.packageName,
            "LIVE_MS" to TRACE_BOUND_MS.toString(),
            "SKIP_WM_SIZE" to "1",
        )
        return shell.run(
            assets.script(
                OUTPUT_DIR, "probe2-0-config.sh", "probe12-0-live-config.sh",
                "probe12-live-start.sh",
                vars = vars,
            ),
        )
    }

    /** Ends the trace (SIGINT, then SIGTERM) and copies it out; probe 7's scripts do both. */
    private fun stopTrace(round: String): String {
        runningTrace = null
        val vars = mapOf("PREFIX" to round, "SKIP_WM_SIZE" to "1")
        return shell.run(
            assets.script(
                OUTPUT_DIR, "probe2-0-config.sh", "probe7-task-stop.sh", "probe7-task-copy.sh",
                vars = vars,
            ),
        )
    }

    /** Whether the notification service holds a record for the app, outside any trace window. */
    private fun recordNotifications(prefix: String, app: LiveUpdateApp, stage: String): String {
        val vars = mapOf(
            "PREFIX" to prefix,
            "PKG" to app.packageName,
            "STAGE" to stage,
            "SKIP_WM_SIZE" to "1",
        )
        return shell.run(assets.script(OUTPUT_DIR, "probe10-notifications.sh", vars = vars))
    }

    /** The records the notification service still holds for either app, after the revoke. */
    private fun notificationRecordsAfterCleanup(): String {
        val vars = mapOf(
            "PREFIX" to "99",
            "PKG" to "$GALLERY|$COMPOSE",
            "STAGE" to "cleanup",
            "SKIP_WM_SIZE" to "1",
        )
        return shell.run(assets.script(OUTPUT_DIR, "probe10-notifications.sh", vars = vars))
    }

    private fun stopAllApps() {
        for (packageName in listOf(GALLERY, COMPOSE)) shell.runPlain("am force-stop $packageName")
        Thread.sleep(STOP_SETTLE_MS)
    }

    private fun setProperty(prefix: String, value: String): String {
        val vars = mapOf(
            "VALUE" to value,
            "SET_FILE" to "$prefix-property-set.txt",
            "READ_FILE" to "$prefix-property-read.txt",
        )
        return shell.run(assets.script(OUTPUT_DIR, "probe2-property.sh", vars = vars))
    }

    private fun flag(value: Boolean) = if (value) 1 else 0

    private companion object {
        const val OUTPUT_DIR = "/sdcard/Download/framebind-probe12"
        const val GALLERY = "dev.framebind.gallery"
        const val COMPOSE = "dev.framebind.composetwin"

        /** The gallery sets `report=0` as every arm probe does; the twin reads no property. */
        val GALLERY_APP = LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)
        val COMPOSE_APP = LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)

        /** The slice names the reader (`scripts/lab-energy-live.ts`) looks for. */
        const val MARKER_START = "fb_tap_start"
        const val MARKER_ADVANCE = "fb_tap_advance"

        /** Rounds per app, each one Start and one Advance (design section 12: 20 rounds each). */
        const val ROUNDS = 20

        /**
         * Start to Advance. Advance must come at least 2 s after Start's post (measure 2); the tap
         * itself takes 50 ms, so a Start post slower than about 1.5 s would still cost the round.
         */
        const val POST_WAIT_MS = 3_500L

        /** After Advance: the post, the 1 s window after it, and the platform's own settling. */
        const val AFTER_ADVANCE_MS = 2_500L

        /** A position that differs from the rehearsal's by more than this counts as moved. */
        const val MOVED_PX = 1f

        const val A11Y_SETTLE_MS = 1_000L
        const val STOP_SETTLE_MS = 500L

        /** A bound only: a round stops its trace itself, about 9 seconds after it starts. */
        const val TRACE_BOUND_MS = 30_000L

        /** No arm or round starts after this: Test Lab stops at 15 minutes, [cleanup] must run. */
        const val MAX_TEST_MS = 720_000L
    }
}
