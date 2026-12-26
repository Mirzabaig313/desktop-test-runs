package dev.framebind.lab.energy

import android.app.Instrumentation
import android.content.pm.PackageManager
import android.graphics.PointF
import android.os.Build
import android.os.SystemClock
import java.util.TimeZone

/**
 * The energy A/B of probes 3 to 6 on a Test Lab Pixel. Each arm force-stops the apps, sets the
 * lab property, starts the app, brings its page up, and runs a measured window of
 * [ArmPlan.armMs] while a background Perfetto trace records the power rails (the first step
 * compiles every app of the run, see [compileApps]; probe 4 also records
 * the scheduling: see the `probe4-*.sh` scripts). A plan with a [ArmPlan.warmUp] starts with an
 * unmeasured arm that runs one arm's workload without a trace or arm files, because the first
 * arm of a run reads high for every app. The window's start and end
 * (`SystemClock.elapsedRealtime`, the trace's own clock) go in the arm's meta file, and
 * `scripts/lab-energy-report.ts` (probes 4 to 6: `scripts/lab-energy-cpu-report.ts`) turns the
 * files into numbers.
 *
 * Every gallery arm's property starts with `report=0`: the gallery turns its frame report on
 * itself, and the twins pay nothing for one (`compare.sh` sets it the same way). G is the gallery
 * with only that key, G0 with `opaque=0` (stage 2 off), GF the gallery's card feed (`open=s2`)
 * and GF0 the feed with `opaque=0`, C the Compose twin and F the
 * Flutter twin (all release builds); `floor` is the probe's empty activity and `rest` the gallery's
 * List page with no input. Probe 5 runs the gallery (G), the Compose twin (C) and the Flutter twin
 * (F) on the feed, the sheets and the transition screens (labels like `Gsheets`); probe 6 runs
 * S6 (the feed with a spinner) with stage 2 in runs, no depth, and stage 3's partial redraw.
 * Probe 9 runs the transition screen in the gallery (`Gtransition`), with the old blended dim,
 * `dim=blend` (`GtransitionBlend`), and with `opaque=0` (`GtransitionNoOpaque`), and in the
 * Compose twin (`Ctransition`); `GtransitionNoDepth` (`depth=0`) is in the table but not in the
 * plan. The [ArmPlan] gives the arms and the scripts.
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
     * The measured window: its start and end on the boot clock (the rails' clock), the wall clock
     * (logcat's `-v epoch`) and the monotonic clock (SurfaceFlinger's timestamps).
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

    /** What the shell scripts around a window printed, and the window itself. */
    private class Measured(val window: Window, val before: String, val after: String)

    /** What is known before the window: the first row or card, and the positions it taps. */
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

    /** The pin step, the warm-up when the plan has one, and one case per arm. */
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

    /** Runs after the steps, also after one threw: stops the apps, restores property and screen. */
    fun cleanup(): String {
        stopAllApps()
        val restored = savedBrightness?.let { brightness.restore(it) } ?: false
        val stats = if (plan.frameStats) "\n${setFrameStats("")}" else ""
        return "${setProperty("99", "")}\nbrightness_restored=${flag(restored)}$stats" +
            "\n${restoreAnimationScales()}"
    }

    /**
     * Writes the scales the run found to `00-animation-scales.txt` (the reader prints them), sets
     * all three to 1 unless the run keeps the phone's own, and logs numbers only (hundredths).
     */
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

    /** Puts back the scales [recordAnimationScales] found, and logs the read-back. */
    private fun restoreAnimationScales(): String {
        val old = savedScales ?: return "animation_restored=0 animation_recorded=0"
        val restored = keepAnimationScales || animationScales.set(old)
        val (window, transition, animator) = animationScales.read().hundredths()
        return "animation_restored=${flag(restored)} animation_now_window_x100=$window " +
            "animation_now_transition_x100=$transition animation_now_animator_x100=$animator"
    }

    /** `debug.framebind.frame_stats`: the gallery logs a `frames=` line a second when it is 1. */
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

    /** An arm that is skipped after its start scripts ran: ends the trace they started. */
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
     * Compiles every app of the plan with `cmd package compile -m speed -f`, as `compare.sh run`
     * does before its window: Test Lab installs the APKs and never compiles them, so a JVM app
     * (the Compose twin above all) ran interpreted or JIT-compiled in its first arm. The apps are
     * those of every pass and of the warm-up, without the probe's own empty activity. The plain
     * shell form is used because it reaches `cmd` where a script in `sh` does not; it gives no
     * exit code, so a compile's status is 0 when its output starts with `Success` and 1 when not.
     * One line per app goes to `00-compile.txt` (`<package>=<status>`, which the reports print).
     * A failed compile is recorded and the run goes on. Returns numbers only for the log.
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

    /**
     * The unmeasured arm before the first one: the workload of [warmUp]'s arm for its length, with
     * accessibility off as in a window, and no trace, no scripts and no arm files. It writes
     * `00-warmup.txt` (the label, the length asked for, the window that ran, and whether it ran),
     * which the reports print.
     */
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
        // Before the apps are stopped, so a trace started here sees the gallery's process start.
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
            // The taps of the window would miss: no window for this arm.
            abandonArmScripts(prefix)
            return log.appendLine("arm_skipped=1 lookup_failed=1").toString()
        }
        val measured = measureWindow(prefix, app, prepared.points, log)
        val (rowAfter, end) = finishArm(app.kind, log, prepared.rowBefore)
        val rows = listOf(prepared.rowBefore?.first, rowAfter?.first)
        writeMeta(prefix, "arm=$number label=$label round=$round", app, measured, rows, end)
        return log.toString()
    }

    /** Opens the page the arm measures and finds what the window needs; null when that failed. */
    private fun prepare(kind: ArmKind, log: StringBuilder): Prepared? = when (kind) {
        ArmKind.LIST_FLINGS, ArmKind.LIST_REST -> Prepared(openListAndReadRow(log), emptyList())
        ArmKind.FEED_FLINGS, ArmKind.SPINNER_REST ->
            Prepared(checkFeedAndReadCard(log), emptyList())
        ArmKind.SHEETS -> steps.prepareSheets(log)?.let { Prepared(cardRow(), it) }
        ArmKind.TRANSITION -> steps.prepareTransition(log)?.let { Prepared(cardRow(), it) }
        ArmKind.FLOOR -> Prepared(null, emptyList())
    }

    private fun cardRow() = reader.firstVisible("Card")

    /**
     * After the window, with accessibility on again: the first row or card, and the end state of
     * the screen (logged, and written to the meta file).
     */
    private fun finishArm(
        kind: ArmKind,
        log: StringBuilder,
        before: Pair<String, Int>?,
    ): Pair<Pair<String, Int>?, ScreenSteps.EndState> {
        if (kind == ArmKind.FLOOR) return null to ScreenSteps.EndState(true, "")
        automation.withAccessibility()
        Thread.sleep(A11Y_SETTLE_MS)
        val after = reader.firstVisible(rowPrefix(kind))
        // Rows are numbered from 1, so 0 stands for "no row read".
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

    /** Opens the List page by tapping the node labelled "List"; returns the first row seen. */
    private fun openListAndReadRow(log: StringBuilder): Pair<String, Int>? {
        val found = steps.waitFor("List", log, "list")
        if (found != null) {
            val tap = newInput().tap(found.bounds.exactCenterX(), found.bounds.exactCenterY())
            log.appendLine("list_tap_accepted=${tap.accepted}")
        }
        Thread.sleep(LIST_SETTLE_MS)
        return reader.firstVisible("Row")
    }

    /** The feed is the start screen with `open=s2` or `open=s6`: its first card should show. */
    private fun checkFeedAndReadCard(log: StringBuilder): Pair<String, Int>? {
        steps.waitFor("Card 1", log, "feed")
        return reader.firstVisible("Card")
    }

    /** The shell steps around the measured window, which runs with accessibility off. */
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
        // A trace that did not start is not waited for.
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

    /** The app's uid, which `dumpsys batterystats` files its numbers under; null when unknown. */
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

    /**
     * Runs the kind's workload for [lengthMs]. [points] are the positions found before it.
     */
    private fun runWindow(kind: ArmKind, points: List<PointF>, lengthMs: Long): Window {
        val input = newInput()
        return when (kind) {
            ArmKind.LIST_FLINGS -> timedWindow(lengthMs, FLING_INTERVAL_MS, 0L) {
                input.fling(LIST_FROM, LIST_TO, LIST_FLING_MS)
            }
            ArmKind.FEED_FLINGS -> timedWindow(lengthMs, FLING_INTERVAL_MS, 0L) { index ->
                // Up, then down, so the feed's few cards never run out of room.
                if (index % 2 == 0) {
                    input.fling(FEED_FROM, FEED_TO, FEED_FLING_MS)
                } else {
                    input.fling(FEED_TO, FEED_FROM, FEED_FLING_MS)
                }
            }
            ArmKind.SHEETS -> timedWindow(lengthMs, CYCLE_MS, CYCLE_MS) {
                // "Done" opens the dialog, "Close" puts the page back: 2 s after each tap.
                halfCycle { input.tap(points[0]) } + halfCycle { input.tap(points[1]) }
            }
            ArmKind.TRANSITION -> timedWindow(lengthMs, CYCLE_MS, CYCLE_MS) {
                // The first "Open" pushes the text page, Back pops it: 2 s after each.
                halfCycle { input.tap(points[0]) } + halfCycle { input.back() }
            }
            ArmKind.LIST_REST, ArmKind.SPINNER_REST, ArmKind.FLOOR ->
                timedWindow(lengthMs, 0L, 0L, null)
        }
    }

    /** One half of a cycle: the input, then a wait so the half lasts [HALF_CYCLE_MS]. */
    private fun halfCycle(send: () -> ProbeInput.Counts): ProbeInput.Counts {
        val half = SystemClock.elapsedRealtime()
        val counts = send()
        sleepUntil(half + HALF_CYCLE_MS)
        return counts
    }

    private operator fun ProbeInput.Counts.plus(other: ProbeInput.Counts) =
        ProbeInput.Counts(accepted + other.accepted, total + other.total)

    /**
     * One [action] every [intervalMs] for [lengthMs] (none when [action] is null: the window is
     * only waited out). An action takes [durationMs] and must end inside the window. The List has
     * 10,000 rows, so flinging one way all window stays in range.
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

        /** The three heavy screens: the gallery's lab key and the twins' `open` extra. */
        private fun heavy(kind: ArmKind, key: String, extra: String) = mapOf(
            "G${kind.metaName}" to app(GALLERY, "report=0,open=$key", kind),
            "C${kind.metaName}" to app(COMPOSE, "", kind, extra),
            "F${kind.metaName}" to app(FLUTTER, "", kind, extra),
        )

        /**
         * The sheets screen with the island dialog: the gallery's lab key `open=s9` and the Compose
         * twin's extra `open=sheets-island`. The same workload as the sheets arms.
         */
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

        /** Longer than the whole test, so the screen stays on in an arm that sends no input. */
        const val SCREEN_TIMEOUT_MS = 30 * 60_000

        const val FLING_INTERVAL_MS = 3_000L

        /** A cycle of sheets and transition: two inputs, 2 s after each, as `compare.sh` does. */
        const val HALF_CYCLE_MS = 2_000L
        const val CYCLE_MS = 2 * HALF_CYCLE_MS

        // The List fling is compare.sh's: half the height in 100 ms. The feed's is the one of
        // battery-ab.sh's feed workload: 60% to 40% of the height in 300 ms.
        const val LIST_FROM = 0.75f
        const val LIST_TO = 0.25f
        const val LIST_FLING_MS = 100L
        const val FEED_FROM = 0.60f
        const val FEED_TO = 0.40f
        const val FEED_FLING_MS = 300L

        /** The rails trace starts before the window and runs [TRACE_TAIL_MS] past it. */
        const val TRACE_SETTLE_S = 2
        const val TRACE_TAIL_MS = 5_000L
        const val TRACE_MAX_WAIT_S = 20

        /** Probe 4's scheduling trace starts just before the window and ends 3 s after it. */
        const val SCHED_MARGIN_MS = 3_000L

        /**
         * Probe 7's thread-history trace starts at the arm's start, before the lookups: it must
         * last through them and the window. It is stopped after the window, so this is a bound.
         */
        const val TASK_TRACE_MARGIN_MS = 45_000L

        const val STOP_SETTLE_MS = 500L
        const val START_SETTLE_MS = 3_000L
        const val LIST_SETTLE_MS = 2_000L
        const val A11Y_SETTLE_MS = 1_000L
    }
}
