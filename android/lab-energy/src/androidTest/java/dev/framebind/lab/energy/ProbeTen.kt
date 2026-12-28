package dev.framebind.lab.energy

import android.app.Instrumentation
import android.graphics.PointF
import android.os.SystemClock
import kotlin.math.abs

/**
 * Which Perfetto sources reach a trace on a lab phone while a live update is started and advanced:
 * input events, binder transactions and `aidl`. `dumpsys notification` is the control that
 * something was posted. A permission the probe granted is revoked in [cleanup]. Note that the trace
 * also holds the accessibility connection's own traffic.
 */
internal class ProbeTen(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
    private val automation: AutomationSwitch,
) {
    private val page = LiveUpdatePage(instrumentation, shell, automation, OUTPUT_DIR)
    private val startedAtMs = SystemClock.elapsedRealtime()

    private val grantedByProbe = mutableSetOf<String>()

    private var runningTrace: String? = null

    fun cases(): List<ProbeCase> = listOf(
        ProbeCase("p10a1", "armGallery") { runArm(1, GALLERY_APP) },
        ProbeCase("p10a2", "armCompose") { runArm(2, COMPOSE_APP) },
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
            // The report lists the trace an arm left.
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

    /** So that [cleanup] still runs within Test Lab's limit. */
    private fun pastDeadline() = SystemClock.elapsedRealtime() - startedAtMs > MAX_TEST_MS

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

    /** Start once, Advance twice. */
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

    /** Start can change the card, so the button is found again. */
    private fun currentAdvance(recorded: PointF, number: Int, log: StringBuilder): PointF {
        val found = page.findAdvance()
        val point = found ?: recorded
        val moved = abs(point.x - recorded.x) > MOVED_PX || abs(point.y - recorded.y) > MOVED_PX
        log.appendLine(
            "advance${number}_found=${flag(found != null)} advance${number}_moved=${flag(moved)}",
        )
        return point
    }

    /** The meta file records how many attempts it took. */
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

        val GALLERY_APP = LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)
        val COMPOSE_APP = LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)

        const val STOP_SETTLE_MS = 500L

        /** Time for the post to settle. */
        const val POST_SETTLE_MS = 4_000L

        /** Longer than the plugin's one second pacing. */
        const val ADVANCE_GAP_MS = 2_500L

        const val MOVED_PX = 1f

        /** Test Lab stops at 10 minutes. */
        const val MAX_TEST_MS = 420_000L

        /** An upper bound. */
        const val TRACE_BOUND_MS = 120_000L
    }
}
