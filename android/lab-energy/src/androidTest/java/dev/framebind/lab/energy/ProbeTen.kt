package dev.framebind.lab.energy

import android.app.Instrumentation
import android.graphics.PointF
import android.os.SystemClock
import kotlin.math.abs

/**
 * Probe 10: the source probe of the Live Updates measure (design section 12). It
 * answers one question per Perfetto source: does it reach a trace recorded from this
 * instrumentation (the shell user's rights, as probes 2, 4 and 7 record theirs) on the Test Lab
 * Pixel's user build, with the release APKs, while a live update is started and advanced? The
 * sources are
 * `android.input.inputevent`, the ftrace event `binder/binder_transaction` and the atrace category
 * `aidl` (`probe10-0-source-config.sh`); `scripts/lab-energy-sources-report.ts` reads the traces.
 *
 * Two arms, the gallery (its Plugins page, reached from Home) and the Compose twin (`open` extra
 * `live-update`). Each arm: the notification permission is granted with `pm grant` when the app
 * lacks it (no dialog to answer; it is revoked in [cleanup] when the probe granted it, so the phone
 * ends as it was found), the app is started, the page is dragged until Start and Advance are both
 * on screen and clear of the system bars (wherever they sit), the trace starts, Start is tapped,
 * Advance is tapped twice (found again before each tap) with a gap longer than the pacing's second,
 * and the trace stops. `dumpsys notification` after Start and after the last Advance is the
 * positive control: a source that is missing from the trace says nothing when no notification
 * record exists. An arm that would start after [MAX_TEST_MS] is skipped, so [cleanup] runs inside
 * Test Lab's 10 minutes. The log lines hold fixed words and numbers only.
 *
 * What the trace holds besides the live update: the accessibility connection's own binder traffic
 * (the test reads the screen through it, also while the trace runs), and, in the gallery, the
 * release build's `FLAG_SECURE`, which the Compose twin does not set.
 */
internal class ProbeTen(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
    private val automation: AutomationSwitch,
) {
    private val page = LiveUpdatePage(instrumentation, shell, automation, OUTPUT_DIR)
    private val startedAtMs = SystemClock.elapsedRealtime()

    /** The packages the probe granted the permission to: [cleanup] revokes exactly these. */
    private val grantedByProbe = mutableSetOf<String>()

    /** The prefix of the trace that is running, so [cleanup] ends it when an arm threw. */
    private var runningTrace: String? = null

    /** The two arms. */
    fun cases(): List<ProbeCase> = listOf(
        ProbeCase("p10a1", "armGallery") { runArm(1, GALLERY_APP) },
        ProbeCase("p10a2", "armCompose") { runArm(2, COMPOSE_APP) },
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
            // Also after an arm threw: the trace it left is listed by the report.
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
        val granted = prepareApp(app, prefix, log, meta)
        val buttons = if (granted) openAndFindButtons(app, prefix, log, meta) else null
        if (buttons == null) {
            log.appendLine("arm_skipped=1")
        } else {
            tapWithTrace(app, prefix, buttons, log, meta)
        }
    }

    /** True after [MAX_TEST_MS]: no new arm starts, so [cleanup] still runs. */
    private fun pastDeadline() = SystemClock.elapsedRealtime() - startedAtMs > MAX_TEST_MS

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

    /** Starts the app, opens the Live update page, and finds Start and Advance; null on failure. */
    private fun openAndFindButtons(
        app: LiveUpdateApp,
        prefix: String,
        log: StringBuilder,
        meta: MutableList<String>,
    ): LiveUpdateButtons? {
        if (!page.open(app, prefix, log)) return null
        val buttons = page.bringButtonsIntoView(log, ::pastDeadline)
        val found = "buttons_found=${flag(buttons != null)}"
        log.appendLine(found)
        meta.add(found)
        return buttons
    }

    /** The trace brackets the taps only: Start once, Advance twice. */
    private fun tapWithTrace(
        app: LiveUpdateApp,
        prefix: String,
        buttons: LiveUpdateButtons,
        log: StringBuilder,
        meta: MutableList<String>,
    ) {
        val input = page.newInput()
        try {
            log.appendLine(startTrace(prefix, app, meta))
            runningTrace = prefix
            val start = input.tap(buttons.start)
            Thread.sleep(POST_SETTLE_MS)
            log.appendLine(recordNotifications(prefix, app, "start"))
            val first = input.tap(currentAdvance(buttons.advance, 1, log))
            Thread.sleep(ADVANCE_GAP_MS)
            val second = input.tap(currentAdvance(buttons.advance, 2, log))
            Thread.sleep(ADVANCE_GAP_MS)
            log.appendLine(recordNotifications(prefix, app, "advance"))
            val taps = "tap_start_accepted=${start.accepted} " +
                "tap_advance_accepted=${first.accepted + second.accepted} " +
                "tap_advance_total=${first.total + second.total}"
            log.appendLine(taps)
            meta.add(taps.replace(" ", "\n"))
        } finally {
            log.appendLine(stopTrace(prefix))
        }
    }

    /**
     * Where Advance is now: Start can change the card, so the button is found again before each
     * tap and the log says whether it moved; the position found before the trace is the fallback.
     */
    private fun currentAdvance(recorded: PointF, number: Int, log: StringBuilder): PointF {
        val found = page.findAdvance()
        val point = found ?: recorded
        val moved = abs(point.x - recorded.x) > MOVED_PX || abs(point.y - recorded.y) > MOVED_PX
        log.appendLine(
            "advance${number}_found=${flag(found != null)} advance${number}_moved=${flag(moved)}",
        )
        return point
    }

    /**
     * Starts the trace. The start script tries the input section first and, when the session does
     * not start with it, again without it: the meta file keeps how many attempts it took and
     * whether the session that runs has the input section.
     */
    private fun startTrace(prefix: String, app: LiveUpdateApp, meta: MutableList<String>): String {
        val vars = scriptVars(prefix, app) + ("SOURCE_MS" to TRACE_BOUND_MS.toString())
        val output = shell.run(
            assets.script(
                OUTPUT_DIR, "probe2-0-config.sh", "probe10-0-source-config.sh",
                "probe10-source-start.sh", vars = vars,
            ),
        )
        for (key in listOf("source_start_attempts", "source_input_section")) {
            Regex("$key=(\\d+)").find(output)?.let { meta.add("$key=${it.groupValues[1]}") }
        }
        return output
    }

    /** Ends the trace (SIGINT, then SIGTERM) and copies it out; probe 7's scripts do both. */
    private fun stopTrace(prefix: String): String {
        runningTrace = null
        val vars = mapOf("PREFIX" to prefix, "SKIP_WM_SIZE" to "1")
        return shell.run(
            assets.script(
                OUTPUT_DIR, "probe2-0-config.sh", "probe7-task-stop.sh", "probe7-task-copy.sh",
                vars = vars,
            ),
        )
    }

    private fun recordNotifications(prefix: String, app: LiveUpdateApp, stage: String): String {
        val vars = scriptVars(prefix, app) + ("STAGE" to stage)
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

    private fun scriptVars(prefix: String, app: LiveUpdateApp) =
        mapOf("PREFIX" to prefix, "PKG" to app.packageName, "SKIP_WM_SIZE" to "1")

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
        const val OUTPUT_DIR = "/sdcard/Download/framebind-probe10"
        const val GALLERY = "dev.framebind.gallery"
        const val COMPOSE = "dev.framebind.composetwin"

        /** The gallery sets `report=0` as every arm probe does; the twin reads no property. */
        val GALLERY_APP = LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)
        val COMPOSE_APP = LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)

        const val STOP_SETTLE_MS = 500L

        /** After Start: the post, the shade's record and the platform's own settling. */
        const val POST_SETTLE_MS = 4_000L

        /** Longer than the plugin's one-second pacing, as design section 12's measure 2 asks. */
        const val ADVANCE_GAP_MS = 2_500L

        /** A position that differs from the recorded one by more than this counts as moved. */
        const val MOVED_PX = 1f

        /** No arm starts after this: Test Lab's timeout is 10 minutes, and [cleanup] must run. */
        const val MAX_TEST_MS = 420_000L

        /** A bound only: the arm stops its trace itself (a few seconds after the taps). */
        const val TRACE_BOUND_MS = 120_000L
    }
}
