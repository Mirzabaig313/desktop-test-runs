package dev.framebind.lab.energy

import android.app.Instrumentation
import android.content.pm.PackageManager
import android.graphics.PointF
import android.os.Build
import android.os.SystemClock
import java.util.TimeZone

/**
 * The energy A/B on a lab phone. Each arm stops the apps, sets the lab property, starts one app and
 * measures a window of [ArmPlan.armMs] while Perfetto records the power rails. The reports in
 * `scripts/` turn the files into numbers.
 *
 * Labels: G is the gallery, C the Compose twin, F the Flutter twin, all release builds. Every
 * gallery arm sets `report=0`, so that the gallery does not report frames on its own.
 */
internal class ArmProbe(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
    private val automation: AutomationSwitch,
    private val plan: ArmPlan,
    private val keepAnimationScales: Boolean = false,
) {
    /**
     * Start and end on three clocks: boot (rails), wall (logcat) and monotonic (SurfaceFlinger).
     */
    private class Window(
        val startMs: Long,
        val endMs: Long,
        val flings: Int,
        val counts: ProbeInput.Counts,
        val startEpochMs: Long,
        val endEpochMs: Long,
        val startMonoNs: Long,
        val endMonoNs: Long,
    )

    private class Measured(val window: Window, val before: String, val after: String)

    private class Prepared(val rowBefore: Pair<String, Int>?, val points: List<PointF>)

    private val appContext = instrumentation.targetContext
    private val control = GalleryControl(appContext)
    private val reader = ScreenReader { automation.roots() }
    private val steps = ScreenSteps(reader, ::newInput)
    private val brightness = ScreenBrightness(instrumentation) { automation.current }
    private var savedBrightness: ScreenBrightness.Saved? = null
    private val animationScales = AnimationScales(instrumentation, { automation.current }, shell)
    private var savedScales: AnimationScales.Scales? = null
    private val startedAtMs = SystemClock.elapsedRealtime()
    private val outputDir = plan.outputDir

    fun cases(): List<ProbeCase> {
        val arms = plan.passes.flatMapIndexed { index, labels -> labels.map { index + 1 to it } }
        val armCases = arms.mapIndexed { index, (round, label) ->
            val number = index + 1
            ProbeCase("p${plan.tag}a$number", "arm$number$label") { runArm(number, round, label) }
        }
        val warmUpCases = plan.warmUp?.let { warmUp ->
            listOf(ProbeCase("p${plan.tag}w", "warmUp${warmUp.label}") { runWarmUp(warmUp) })
        } ?: emptyList()
        return listOf(ProbeCase("p${plan.tag}s0", "pinBrightness", ::pinBrightness)) +
            warmUpCases + armCases
    }

    /** Also runs after a step threw. */
    fun cleanup(): String {
        stopAllApps()
        val restored = savedBrightness?.let { brightness.restore(it) } ?: false
        val stats = if (plan.frameStats) "\n${setFrameStats("")}" else ""
        return "${setProperty("99", "")}\nbrightness_restored=${flag(restored)}$stats" +
            "\n${restoreAnimationScales()}"
    }

    private fun recordAnimationScales(): String {
        val old = animationScales.read()
        savedScales = old
        val (window, transition, animator) = old.hundredths()
        val mode = if (keepAnimationScales) "keep" else "set"
        shell.writeText(
            outputDir,
            "00-animation-scales.txt",
            "mode=$mode\nwindow_x100=$window\ntransition_x100=$transition\nanimator_x100=$animator",
        )
        val applied = keepAnimationScales || animationScales.set(AnimationScales.NORMAL)
        return "animation_old_window_x100=$window animation_old_transition_x100=$transition " +
            "animation_old_animator_x100=$animator animation_keep=${flag(keepAnimationScales)} " +
            "animation_set_ok=${flag(applied)}"
    }

    /** Restores the scales the run found. */
    private fun restoreAnimationScales(): String {
        val old = savedScales ?: return "animation_restored=0 animation_recorded=0"
        val restored = keepAnimationScales || animationScales.set(old)
        val (window, transition, animator) = animationScales.read().hundredths()
        return "animation_restored=${flag(restored)} animation_now_window_x100=$window " +
            "animation_now_transition_x100=$transition animation_now_animator_x100=$animator"
    }

    private fun setFrameStats(value: String): String {
        val vars = mapOf("FS_VALUE" to value, "FS_FILE" to "00-frame-stats-set.txt")
        return shell.run(assets.script(outputDir, "probe7-frame-stats.sh", vars = vars))
    }

    private fun startArmScripts(prefix: String): String {
        val vars = plan.extraVars + mapOf(
            "PREFIX" to prefix,
            "TASK_MS" to (plan.armMs + TASK_TRACE_MARGIN_MS).toString(),
        )
        val names = plan.armStartScripts.toTypedArray()
        return shell.run(assets.script(outputDir, *names, vars = vars))
    }

    /** Ends the trace of an arm that is skipped. */
    private fun abandonArmScripts(prefix: String) {
        if (plan.armStartScripts.isEmpty()) return
        val vars = plan.extraVars + ("PREFIX" to prefix)
        shell.run(
            assets.script(
                outputDir, "probe2-0-config.sh", "probe7-task-stop.sh", "probe7-task-copy.sh",
                vars = vars,
            ),
        )
    }

    /**
     * Compiles every app of the plan, as Test Lab only installs them and the first arm would run
     * interpreted. The plain shell form reaches `cmd` but gives no exit code, so success is read
     * from the output. A failure is recorded and the run goes on.
     */
    private fun compileApps(): String {
        val labels = plan.passes.flatten() + listOfNotNull(plan.warmUp?.label)
        val packages = labels.map { APPS.getValue(it).packageName }.distinct().filter { it != LAB }
        val lines = packages.map { packageName ->
            val output = shell.runPlain("cmd package compile -m speed -f $packageName")
            val status = if (output.trimStart().startsWith("Success")) 0 else 1
            "$packageName=$status"
        }
        shell.writeText(outputDir, "00-compile.txt", lines.joinToString("\n"))
        val failed = lines.count { !it.endsWith("=0") }
        return "compile_apps=${lines.size} compile_failed=$failed"
    }

    private fun pinBrightness(): String {
        val saved = brightness.read()
        savedBrightness = saved
        val pinned = brightness.pin(PINNED_BRIGHTNESS, SCREEN_TIMEOUT_MS)
        val old = listOf(
            "old_mode=${saved.mode}",
            "old_level=${saved.level}",
            "old_timeout_ms=${saved.timeoutMs}",
        ).joinToString("\n")
        shell.writeText(outputDir, "00-brightness.txt", old)
        val stats = if (plan.frameStats) "\n${setFrameStats("1")}" else ""
        return "brightness_old_mode=${saved.mode.coerceAtLeast(0)} " +
            "brightness_old_level=${saved.level.coerceAtLeast(0)} " +
            "screen_timeout_old_s=${saved.timeoutMs.coerceAtLeast(0) / 1000} " +
            "brightness_pinned=${flag(pinned)}$stats\n${recordAnimationScales()}\n${compileApps()}"
    }

    /** The warm-up's workload, without trace, scripts or arm files. */
    private fun runWarmUp(warmUp: WarmUp): String {
        val app = APPS.getValue(warmUp.label)
        val log = StringBuilder()
        automation.withAccessibility()
        stopAllApps()
        log.appendLine(setProperty("00-warmup", app.property))
        val extras = app.openExtra?.let { mapOf("open" to it) } ?: emptyMap()
        val startError = control.startActivity(app.packageName, app.activity, extras)
        Thread.sleep(START_SETTLE_MS)
        val prepared = if (startError == null) prepare(app.kind, log) else null
        if (prepared == null) {
            writeWarmUp(warmUp, 0L, skipped = true)
            return log.appendLine("warmup_skipped=1").toString()
        }
        log.appendLine("accessibility_off_ok=${flag(automation.withoutAccessibility())}")
        Thread.sleep(A11Y_SETTLE_MS)
        val window = runWindow(app.kind, prepared.points, warmUp.ms)
        writeWarmUp(warmUp, window.endMs - window.startMs, skipped = false)
        return log.appendLine("warmup_window_ms=${window.endMs - window.startMs}").toString()
    }

    private fun writeWarmUp(warmUp: WarmUp, windowMs: Long, skipped: Boolean) {
        val text = listOf(
            "label=${warmUp.label}",
            "requested_ms=${warmUp.ms}",
            "window_ms=$windowMs",
            "skipped=${flag(skipped)}",
        )
        shell.writeText(outputDir, "00-warmup.txt", text.joinToString("\n"))
    }

    private fun runArm(number: Int, round: Int, label: String): String {
        if (SystemClock.elapsedRealtime() - startedAtMs > plan.maxTestMs) {
            return "arm_skipped=1 deadline_reached=1"
        }
        val app = APPS.getValue(label)
        val prefix = "arm-" + number.toString().padStart(2, '0')
        val log = StringBuilder()
        automation.withAccessibility()
        // Before the apps are stopped, so that the trace sees the gallery's start.
        if (plan.armStartScripts.isNotEmpty()) log.appendLine(startArmScripts(prefix))
        stopAllApps()
        log.appendLine(setProperty(prefix, app.property))
        val extras = app.openExtra?.let { mapOf("open" to it) } ?: emptyMap()
        val startError = control.startActivity(app.packageName, app.activity, extras)
        if (startError != null) {
            shell.writeText(outputDir, "$prefix-start-error.txt", startError)
            abandonArmScripts(prefix)
            return "arm_skipped=1 start_threw=1"
        }
        Thread.sleep(START_SETTLE_MS)
        val prepared = prepare(app.kind, log)
        if (prepared == null) {
            // The taps would miss: no window.
            abandonArmScripts(prefix)
            return log.appendLine("arm_skipped=1 lookup_failed=1").toString()
        }
        val measured = measureWindow(prefix, app, prepared.points, log)
        val (rowAfter, end) = finishArm(app.kind, log, prepared.rowBefore)
        val rows = listOf(prepared.rowBefore?.first, rowAfter?.first)
        writeMeta(prefix, "arm=$number label=$label round=$round", app, measured, rows, end)
        return log.toString()
    }

    /** Null when it failed. */
    private fun prepare(kind: ArmKind, log: StringBuilder): Prepared? = when (kind) {
        ArmKind.LIST_FLINGS, ArmKind.LIST_REST -> Prepared(openListAndReadRow(log), emptyList())
        ArmKind.FEED_FLINGS, ArmKind.SPINNER_REST ->
            Prepared(checkFeedAndReadCard(log), emptyList())
        ArmKind.SHEETS -> steps.prepareSheets(log)?.let { Prepared(cardRow(), it) }
        ArmKind.TRANSITION -> steps.prepareTransition(log)?.let { Prepared(cardRow(), it) }
        ArmKind.FLOOR -> Prepared(null, emptyList())
    }

    private fun cardRow() = reader.firstVisible("Card")

    private fun finishArm(
        kind: ArmKind,
        log: StringBuilder,
        before: Pair<String, Int>?,
    ): Pair<Pair<String, Int>?, ScreenSteps.EndState> {
        if (kind == ArmKind.FLOOR) return null to ScreenSteps.EndState(true, "")
        automation.withAccessibility()
        Thread.sleep(A11Y_SETTLE_MS)
        val after = reader.firstVisible(rowPrefix(kind))
        // Rows are numbered from 1; 0 means none read.
        val first = before?.second ?: 0
        val last = after?.second ?: 0
        log.appendLine("first_row_before=$first first_row_after=$last")
        log.appendLine("rows_moved=${flag(first != 0 && last != 0 && first != last)}")
        val end = steps.endState(kind)
        log.appendLine("end_state_ok=${flag(end.ok)} ${end.details}")
        return after to end
    }

    private fun rowPrefix(kind: ArmKind) = when (kind) {
        ArmKind.LIST_FLINGS, ArmKind.LIST_REST -> "Row"
        else -> "Card"
    }

    private fun openListAndReadRow(log: StringBuilder): Pair<String, Int>? {
        val found = steps.waitFor("List", log, "list")
        if (found != null) {
            val tap = newInput().tap(found.bounds.exactCenterX(), found.bounds.exactCenterY())
            log.appendLine("list_tap_accepted=${tap.accepted}")
        }
        Thread.sleep(LIST_SETTLE_MS)
        return reader.firstVisible("Row")
    }

    /** With `open=s2` or `s6` the feed is the start screen. */
    private fun checkFeedAndReadCard(log: StringBuilder): Pair<String, Int>? {
        steps.waitFor("Card 1", log, "feed")
        return reader.firstVisible("Card")
    }

    /** Accessibility is off during the window. */
    private fun measureWindow(
        prefix: String,
        app: ArmApp,
        points: List<PointF>,
        log: StringBuilder,
    ): Measured {
        log.appendLine("accessibility_off_ok=${flag(automation.withoutAccessibility())}")
        Thread.sleep(A11Y_SETTLE_MS)
        val vars = plan.extraVars + mapOf(
            "PREFIX" to prefix,
            "PKG" to app.packageName,
            "APP_UID" to (uidOf(app.packageName)?.toString() ?: ""),
            "TRACE_MS" to (plan.armMs + TRACE_SETTLE_S * 1_000L + TRACE_TAIL_MS).toString(),
            "SCHED_MS" to (plan.armMs + SCHED_MARGIN_MS).toString(),
            "SETTLE_S" to TRACE_SETTLE_S.toString(),
            "MAX_WAIT_S" to TRACE_MAX_WAIT_S.toString(),
        )
        val before = windowScript(plan.beforeScripts, vars)
        val traceStarted = valueOf(before, "perfetto_start_exit") == 0
        val window = runWindow(app.kind, points, plan.armMs)
        val after = windowScript(
            plan.afterScripts,
            vars + ("TRACE_STARTED" to if (traceStarted) "1" else "0"),
        )
        log.appendLine(before)
        log.appendLine(after)
        log.appendLine(
            "window_ms=${window.endMs - window.startMs} flings_sent=${window.flings} " +
                "events_accepted=${window.counts.accepted} events_total=${window.counts.total}",
        )
        return Measured(window, before, after)
    }

    /** Null when unknown. */
    private fun uidOf(packageName: String): Int? {
        val packages = appContext.packageManager
        try {
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                packages.getPackageUid(packageName, PackageManager.PackageInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                packages.getPackageUid(packageName, 0)
            }
        } catch (_: PackageManager.NameNotFoundException) {
            return null
        }
    }

    private fun windowScript(names: List<String>, vars: Map<String, String>) =
        shell.run(assets.script(outputDir, *names.toTypedArray(), vars = vars))

    private fun runWindow(kind: ArmKind, points: List<PointF>, lengthMs: Long): Window {
        val input = newInput()
        return when (kind) {
            ArmKind.LIST_FLINGS -> timedWindow(lengthMs, FLING_INTERVAL_MS, 0L) {
                input.fling(LIST_FROM, LIST_TO, LIST_FLING_MS)
            }
            ArmKind.FEED_FLINGS -> timedWindow(lengthMs, FLING_INTERVAL_MS, 0L) { index ->
                // Up, then down, as the feed is short.
                if (index % 2 == 0) {
                    input.fling(FEED_FROM, FEED_TO, FEED_FLING_MS)
                } else {
                    input.fling(FEED_TO, FEED_FROM, FEED_FLING_MS)
                }
            }
            ArmKind.SHEETS -> timedWindow(lengthMs, CYCLE_MS, CYCLE_MS) {
                halfCycle { input.tap(points[0]) } + halfCycle { input.tap(points[1]) }
            }
            ArmKind.TRANSITION -> timedWindow(lengthMs, CYCLE_MS, CYCLE_MS) {
                halfCycle { input.tap(points[0]) } + halfCycle { input.back() }
            }
            ArmKind.LIST_REST, ArmKind.SPINNER_REST, ArmKind.FLOOR ->
                timedWindow(lengthMs, 0L, 0L, null)
        }
    }

    private fun halfCycle(send: () -> ProbeInput.Counts): ProbeInput.Counts {
        val half = SystemClock.elapsedRealtime()
        val counts = send()
        sleepUntil(half + HALF_CYCLE_MS)
        return counts
    }

    private operator fun ProbeInput.Counts.plus(other: ProbeInput.Counts) =
        ProbeInput.Counts(accepted + other.accepted, total + other.total)

    /**
     * One [action] every [intervalMs], or only a wait when it is null. The List is long enough to
     * fling one way all window.
     */
    private fun timedWindow(
        lengthMs: Long,
        intervalMs: Long,
        durationMs: Long,
        action: ((Int) -> ProbeInput.Counts)?,
    ): Window {
        val start = SystemClock.elapsedRealtime()
        val startEpoch = System.currentTimeMillis()
        val startMono = System.nanoTime()
        var accepted = 0
        var total = 0
        var count = 0
        while (action != null && count * intervalMs + maxOf(durationMs, 1L) <= lengthMs) {
            sleepUntil(start + count * intervalMs)
            val counts = action(count)
            accepted += counts.accepted
            total += counts.total
            count++
        }
        sleepUntil(start + lengthMs)
        val end = SystemClock.elapsedRealtime()
        return Window(
            start, end, count, ProbeInput.Counts(accepted, total),
            startEpoch, System.currentTimeMillis(), startMono, System.nanoTime(),
        )
    }

    private fun writeMeta(
        prefix: String,
        ids: String,
        app: ArmApp,
        measured: Measured,
        rows: List<String?>,
        end: ScreenSteps.EndState,
    ) {
        val window = measured.window
        val text = ids.split(' ') + listOf(
            "kind=${app.kind.metaName}",
            "package=${app.packageName}",
            "uid=${uidOf(app.packageName) ?: ""}",
            "property=${app.property}",
            "window_start_ms=${window.startMs}",
            "window_end_ms=${window.endMs}",
            "window_start_epoch_ms=${window.startEpochMs}",
            "window_end_epoch_ms=${window.endEpochMs}",
            "window_start_mono_ns=${window.startMonoNs}",
            "window_end_mono_ns=${window.endMonoNs}",
            "utc_offset_min=${TimeZone.getDefault().getOffset(window.startEpochMs) / 60_000}",
            "arm_ms=${plan.armMs}",
            "flings=${window.flings}",
            "events_accepted=${window.counts.accepted}",
            "events_total=${window.counts.total}",
            "thermal_before=${valueOf(measured.before, "thermal_before") ?: -1}",
            "thermal_after=${valueOf(measured.after, "thermal_after") ?: -1}",
            "trace_copied_bytes=${valueOf(measured.after, "trace_copied_bytes") ?: 0}",
            "sched_trace_bytes=${valueOf(measured.after, "sched_trace_bytes") ?: 0}",
            "end_state_ok=${flag(end.ok)}",
            "end_state_details=${end.details}",
            "first_row_before_text=${rows[0] ?: ""}",
            "first_row_after_text=${rows[1] ?: ""}",
        )
        shell.writeText(outputDir, "$prefix-meta.txt", text.joinToString("\n"))
    }

    private fun valueOf(output: String, key: String): Int? {
        val pattern = Regex("(?m)(?:^| )${Regex.escape(key)}=(\\d+)")
        return pattern.find(output)?.groupValues?.get(1)?.toIntOrNull()
    }

    private fun stopAllApps() {
        for (packageName in PACKAGES) shell.runPlain("am force-stop $packageName")
        Thread.sleep(STOP_SETTLE_MS)
    }

    private fun setProperty(prefix: String, value: String): String {
        val vars = mapOf(
            "VALUE" to value,
            "SET_FILE" to "$prefix-property-set.txt",
            "READ_FILE" to "$prefix-property-read.txt",
        )
        return shell.run(assets.script(outputDir, "probe2-property.sh", vars = vars))
    }

    private fun newInput(): ProbeInput {
        val metrics = appContext.resources.displayMetrics
        return ProbeInput({ automation.current }, metrics.widthPixels, metrics.heightPixels)
    }

    private fun sleepUntil(elapsedMs: Long) {
        val wait = elapsedMs - SystemClock.elapsedRealtime()
        if (wait > 0) Thread.sleep(wait)
    }

    private fun flag(value: Boolean) = if (value) 1 else 0

    private companion object {
        const val GALLERY = "dev.framebind.gallery"
        const val COMPOSE = "dev.framebind.composetwin"
        const val FLUTTER = "dev.framebind.fluttertwin"
        const val LAB = "dev.framebind.lab.energy"
        val PACKAGES = listOf(GALLERY, COMPOSE, FLUTTER)

        private fun app(pkg: String, property: String, kind: ArmKind, extra: String? = null) =
            ArmApp(pkg, "$pkg.MainActivity", property, kind, extra)

        private fun heavy(kind: ArmKind, key: String, extra: String) = mapOf(
            "G${kind.metaName}" to app(GALLERY, "report=0,open=$key", kind),
            "C${kind.metaName}" to app(COMPOSE, "", kind, extra),
            "F${kind.metaName}" to app(FLUTTER, "", kind, extra),
        )

        /** The sheets workload with the island dialog. */
        private fun islandSheets() = mapOf(
            "Gisland" to app(GALLERY, "report=0,open=s9", ArmKind.SHEETS),
            "Cisland" to app(COMPOSE, "", ArmKind.SHEETS, "sheets-island"),
        )

        val APPS = mapOf(
            "G" to app(GALLERY, "report=0", ArmKind.LIST_FLINGS),
            "G0" to app(GALLERY, "report=0,opaque=0", ArmKind.LIST_FLINGS),
            "C" to app(COMPOSE, "", ArmKind.LIST_FLINGS),
            "F" to app(FLUTTER, "", ArmKind.LIST_FLINGS),
            "GF" to app(GALLERY, "report=0,open=s2", ArmKind.FEED_FLINGS),
            "GF0" to app(GALLERY, "report=0,open=s2,opaque=0", ArmKind.FEED_FLINGS),
            "rest" to app(GALLERY, "report=0", ArmKind.LIST_REST),
            "S6" to app(GALLERY, "report=0,open=s6", ArmKind.SPINNER_REST),
            "S6r" to app(GALLERY, "report=0,open=s6,depth=0", ArmKind.SPINNER_REST),
            "S6p" to app(GALLERY, "report=0,open=s6,depth=0,partial=1", ArmKind.SPINNER_REST),
            "S7" to app(GALLERY, "report=0,open=s7", ArmKind.TRANSITION),
            "GtransitionNoDepth" to app(GALLERY, "report=0,open=s7,depth=0", ArmKind.TRANSITION),
            "GtransitionBlend" to app(GALLERY, "report=0,open=s7,dim=blend", ArmKind.TRANSITION),
            "GtransitionNoOpaque" to app(GALLERY, "report=0,open=s7,opaque=0", ArmKind.TRANSITION),
            "floor" to ArmApp(LAB, "$LAB.LabActivity", "", ArmKind.FLOOR),
        ) + heavy(ArmKind.FEED_FLINGS, "s2", "feed") +
            heavy(ArmKind.SHEETS, "s3", "sheets") +
            heavy(ArmKind.TRANSITION, "s7", "transition") + islandSheets()

        const val PINNED_BRIGHTNESS = 128

        /** Longer than the test, so the screen stays on without input. */
        const val SCREEN_TIMEOUT_MS = 30 * 60_000

        const val FLING_INTERVAL_MS = 3_000L

        /** As `compare.sh`. */
        const val HALF_CYCLE_MS = 2_000L
        const val CYCLE_MS = 2 * HALF_CYCLE_MS

        // The List fling is compare.sh's, the feed fling battery-ab.sh's.
        const val LIST_FROM = 0.75f
        const val LIST_TO = 0.25f
        const val LIST_FLING_MS = 100L
        const val FEED_FROM = 0.60f
        const val FEED_TO = 0.40f
        const val FEED_FLING_MS = 300L

        /** The rails trace starts before the window and ends after it. */
        const val TRACE_SETTLE_S = 2
        const val TRACE_TAIL_MS = 5_000L
        const val TRACE_MAX_WAIT_S = 20

        const val SCHED_MARGIN_MS = 3_000L

        /** An upper bound: the trace is stopped after the window. */
        const val TASK_TRACE_MARGIN_MS = 45_000L

        const val STOP_SETTLE_MS = 500L
        const val START_SETTLE_MS = 3_000L
        const val LIST_SETTLE_MS = 2_000L
        const val A11Y_SETTLE_MS = 1_000L
    }
}
