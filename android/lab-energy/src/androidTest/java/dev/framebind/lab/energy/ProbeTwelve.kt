package dev.framebind.lab.energy

import android.app.Instrumentation
import android.graphics.PointF
import android.os.SystemClock
import android.os.Trace
import kotlin.math.abs

/**
 * The Live Updates measure: [ROUNDS] rounds of a Start and an Advance tap in the gallery and the
 * Compose twin, each with its own Perfetto trace. Positions are found in a first round with
 * accessibility on; the measured rounds run with it off. A marker slice and a clock stamp precede
 * each tap. `scripts/lab-energy-live-report.ts` reads the traces.
 */
internal class ProbeTwelve(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
    private val automation: AutomationSwitch,
) {
    private val page = LiveUpdatePage(instrumentation, shell, automation, OUTPUT_DIR)
    private val startedAtMs = SystemClock.elapsedRealtime()

    private val grantedByProbe = mutableSetOf<String>()

    private var runningTrace: String? = null

    private var compiled = false

    fun cases(): List<ProbeCase> = listOf(
        ProbeCase("p12a1", "armGallery") { runArm(1, GALLERY_APP) },
        ProbeCase("p12a2", "armCompose") { runArm(2, COMPOSE_APP) },
    )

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

    private fun pastDeadline() = SystemClock.elapsedRealtime() - startedAtMs > MAX_TEST_MS

    private fun compileApps(): String {
        val lines = listOf(GALLERY, COMPOSE).map { packageName ->
            val output = shell.runPlain("cmd package compile -m speed -f $packageName")
            "$packageName=${if (output.trimStart().startsWith("Success")) 0 else 1}"
        }
        shell.writeText(OUTPUT_DIR, "00-compile.txt", lines.joinToString("\n"))
        return "compile_apps=${lines.size} compile_failed=${lines.count { !it.endsWith("=0") }}"
    }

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
     * Finds Start where a round taps it (after an Advance) and Advance likewise, as the layout may
     * move them. Null if not found.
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

    /** Records `start_moved` and `advance_moved`: whether the rounds' positions still held. */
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

    /** The stamp is written after the tap, so nothing runs between marker and tap. */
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

    private fun recordNotifications(prefix: String, app: LiveUpdateApp, stage: String): String {
        val vars = mapOf(
            "PREFIX" to prefix,
            "PKG" to app.packageName,
            "STAGE" to stage,
            "SKIP_WM_SIZE" to "1",
        )
        return shell.run(assets.script(OUTPUT_DIR, "probe10-notifications.sh", vars = vars))
    }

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

        val GALLERY_APP = LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)
        val COMPOSE_APP = LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)

        const val MARKER_START = "fb_tap_start"
        const val MARKER_ADVANCE = "fb_tap_advance"

        /** Per app. */
        const val ROUNDS = 20

        /** Advance must come at least 2 s after Start's post. */
        const val POST_WAIT_MS = 3_500L

        /** The post, the second after it, and settling. */
        const val AFTER_ADVANCE_MS = 2_500L

        const val MOVED_PX = 1f

        const val A11Y_SETTLE_MS = 1_000L
        const val STOP_SETTLE_MS = 500L

        /** An upper bound. */
        const val TRACE_BOUND_MS = 30_000L

        /** Test Lab stops at 15 minutes. */
        const val MAX_TEST_MS = 720_000L
    }
}
