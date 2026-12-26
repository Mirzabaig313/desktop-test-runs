package dev.framebind.lab.energy

/** What an arm does in its measured window. */
internal enum class ArmKind(val metaName: String) {
    /** The List page, flung upward every 3 s. */
    LIST_FLINGS("fling"),

    /** The card feed (gallery key `open=s2`, twins' extra `open=feed`), flung up and down. */
    FEED_FLINGS("feed"),

    /**
     * The feed under an opaque sheet: tap "Done" (a dialog opens), tap "Close", every 4 s. The
     * island arms (labels `Gisland` and `Cisland`) run this kind too: their dialog is the
     * island dialog, and its "Done" and "Close" are found and tapped the same way.
     */
    SHEETS("sheets"),

    /** The feed with Open buttons: tap the first "Open" (a page is pushed), Back, every 4 s. */
    TRANSITION("transition"),

    /** The gallery's List page with no input. */
    LIST_REST("rest"),

    /** The gallery's S6 (the feed with a spinner, `open=s6`) with no input. */
    SPINNER_REST("s6"),

    /** The probe's own empty activity in front, no input: the floor of the rails. */
    FLOOR("floor"),
}

/**
 * One app of the A/B: package, activity to start, lab property, what the window does, and the
 * string extra `open` that the twins read at activity start (null for none).
 */
internal class ArmApp(
    val packageName: String,
    val activity: String,
    val property: String,
    val kind: ArmKind,
    val openExtra: String? = null,
)

/**
 * An unmeasured arm before the first measured one. It runs the workload of the arm [label] for
 * [ms] and writes `00-warmup.txt`, no arm files: the first arm of a run reads high for every app
 * (the 2026-12-03 feed rerun), so the run's start is spent here instead of on the first app.
 */
internal class WarmUp(val label: String, val ms: Long)

/**
 * The arms of one probe and the scripts around its windows. Each pass is a list of arm labels; an
 * arm's round is the pass's number. [beforeScripts] and [afterScripts] are asset names, run in
 * order in one shell around the window; [extraVars] are shell variables for them. [armMs] is the
 * length of the measured window; [warmUp] is null for a probe with no warm-up arm.
 */
internal class ArmPlan(
    val tag: String,
    val outputDir: String,
    val armMs: Long,
    val passes: List<List<String>>,
    val beforeScripts: List<String>,
    val afterScripts: List<String>,
    val extraVars: Map<String, String>,
    /** Scripts run at the very start of an arm, before the apps are stopped. */
    val armStartScripts: List<String> = emptyList(),
    /** Whether `debug.framebind.frame_stats` is 1 for the run (the gallery logs `frames=`). */
    val frameStats: Boolean = false,
    val warmUp: WarmUp? = null,
    /** No new arm starts after this: the plan's Test Lab timeout less the last arm's time. */
    val maxTestMs: Long = DEFAULT_MAX_TEST_MS,
) {
    companion object {
        private const val ARM_MS = 60_000L

        /** For the 30-minute timeout of probes 3, 4 and 6; probes 7 and 8 stop at their own. */
        private const val DEFAULT_MAX_TEST_MS = 27 * 60_000L

        /**
         * The warm-up's length. On the 2026-12-03 rerun the first pass's three feed arms (windows
         * at about 35, 110 and 185 s) read 376, 303 and 319 mW of CPU against 196, 224 and 206 in
         * the second pass, and the transition arms from about 260 s agreed between passes. 120 s
         * covers the first two minutes, where the excess is largest; the third arm's excess is
         * not covered, and the first run with a warm-up shows whether it needs more.
         */
        private const val WARM_UP_MS = 120_000L

        /** Probe 3: the A/B of the gallery against the twins, 16 arms. */
        val THREE = ArmPlan(
            tag = "3",
            outputDir = "/sdcard/Download/framebind-probe3",
            armMs = ARM_MS,
            passes = List(2) { listOf("G", "G0", "C", "F", "F", "C", "G0", "G") },
            beforeScripts = listOf("probe2-0-config.sh", "probe3-before-window.sh"),
            afterScripts = listOf("probe2-0-config.sh", "probe3-after-window.sh"),
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            warmUp = WarmUp("G", WARM_UP_MS),
        )

        private val FOUR_FIRST = listOf("floor", "G", "GF", "C", "F", "GF0", "rest")

        /**
         * Probe 4: where the CPU power goes. Each app once in a pass, and the second pass runs the
         * first pass backwards, so an app that is early in one is late in the other. 14 arms. G0
         * (probe 3 has it) is left out for time.
         */
        val FOUR = ArmPlan(
            tag = "4",
            outputDir = "/sdcard/Download/framebind-probe4",
            armMs = ARM_MS,
            passes = listOf(FOUR_FIRST, FOUR_FIRST.reversed()),
            beforeScripts = listOf(
                "probe2-0-config.sh",
                "probe4-0-snapshot.sh",
                "probe4-0-sched-config.sh",
                "probe3-before-window.sh",
                "probe4-sched-start.sh",
            ),
            afterScripts = listOf(
                "probe2-0-config.sh",
                "probe4-0-snapshot.sh",
                "probe4-snap-after.sh",
                "probe3-after-window.sh",
                "probe4-sched-copy.sh",
            ),
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            // The first arm is the floor, an empty activity: the warm-up runs the gallery's List.
            warmUp = WarmUp("G", WARM_UP_MS),
        )

        // Probes 5 and 6 read the rails, /proc and batterystats, with no scheduling trace.
        private val SNAPSHOT_BEFORE = listOf(
            "probe2-0-config.sh",
            "probe4-0-snapshot.sh",
            "probe3-before-window.sh",
            "probe5-snap-before.sh",
        )
        private val SNAPSHOT_AFTER = listOf(
            "probe2-0-config.sh",
            "probe4-0-snapshot.sh",
            "probe4-snap-after.sh",
            "probe3-after-window.sh",
        )

        private fun fiveScreen(screen: String) = listOf("G", "C", "F").map { app -> app + screen }

        // The island dialog has no Flutter twin: the gallery and the Compose twin only.
        private val FIVE_FIRST = fiveScreen("feed") + fiveScreen("sheets") +
            listOf("Gisland", "Cisland") + fiveScreen("transition")

        /**
         * Probe 5: the three heavy screens (feed, sheets, transition) in the gallery, the Compose
         * twin and the Flutter twin, and the sheets with the island dialog in the gallery and the
         * Compose twin. Two passes, the second backwards: 22 arms. The window is 40 s, so that the
         * 22 arms and their lookups before the window fit in 27 minutes (18 arms of 50 s took
         * about 24). The 120 s warm-up and its lookups bring the run to about 1,815 s, so its
         * timeout is 35 minutes (`scripts/lab-energy.sh`) and its guard 32: the last arm starts at
         * about 1,740 s and ends at about 1,815 s, 285 s inside the timeout.
         */
        val FIVE = ArmPlan(
            tag = "5",
            outputDir = "/sdcard/Download/framebind-probe5",
            armMs = 40_000L,
            passes = listOf(FIVE_FIRST, FIVE_FIRST.reversed()),
            beforeScripts = SNAPSHOT_BEFORE,
            afterScripts = SNAPSHOT_AFTER,
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            warmUp = WarmUp("Gfeed", WARM_UP_MS),
            maxTestMs = 32 * 60_000L,
        )

        /**
         * Probe 7: why S6 and S7 cost as much as drawing every refresh. 8 arms of 40 s (S6 three
         * times, S7 three times, the List at rest twice, in rotating order). Each arm records the
         * gallery's own `frames=` lines, the compositor's frame counts, and a thread-history trace
         * that starts before the gallery does.
         */
        val SEVEN = ArmPlan(
            tag = "7",
            outputDir = "/sdcard/Download/framebind-probe7",
            armMs = 40_000L,
            passes = listOf(
                listOf("S6", "S7", "rest"),
                listOf("S7", "rest", "S6"),
                listOf("S7", "S6"),
            ),
            beforeScripts = listOf(
                "probe2-0-config.sh",
                "probe4-0-snapshot.sh",
                "probe3-before-window.sh",
                "probe7-sf-before.sh",
                "probe5-snap-before.sh",
            ),
            afterScripts = listOf(
                "probe2-0-config.sh",
                "probe4-0-snapshot.sh",
                "probe4-snap-after.sh",
                "probe7-task-stop.sh",
                "probe7-sf-after.sh",
                "probe7-logcat.sh",
                "probe3-after-window.sh",
                "probe7-task-copy.sh",
            ),
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            armStartScripts = listOf(
                "probe2-0-config.sh",
                "probe7-0-task-config.sh",
                "probe7-task-start.sh",
            ),
            frameStats = true,
            warmUp = WarmUp("S6", WARM_UP_MS),
        )

        private val EIGHT_FIRST = listOf("feed", "transition").flatMap { screen ->
            listOf("G", "C", "F").map { app -> app + screen }
        }

        // Probes 8 and 9 read the rails, /proc, batterystats, SurfaceFlinger's frame counts for the
        // app's layer, and its whole dump (the HWC composition type), with no scheduling trace.
        private val COMPOSITOR_BEFORE = listOf(
            "probe2-0-config.sh",
            "probe4-0-snapshot.sh",
            "probe3-before-window.sh",
            "probe7-sf-before.sh",
            "probe5-snap-before.sh",
        )
        private val COMPOSITOR_AFTER = listOf(
            "probe2-0-config.sh",
            "probe4-0-snapshot.sh",
            "probe4-snap-after.sh",
            "probe7-sf-after.sh",
            "probe8-sf-dump.sh",
            "probe7-logcat.sh",
            "probe3-after-window.sh",
        )

        /**
         * Probe 8: what the compositor does per presented frame of each app's own layer, on the
         * feed and the transition screens of the gallery (G), the Compose twin (C) and the Flutter
         * twin (F). 12 arms of 40 s (each app and screen twice, the second pass backwards). Each
         * arm records SurfaceFlinger's frame counts for the app's layer, `dumpsys SurfaceFlinger`
         * once after the window (the HWC layer table has each layer's composition type), `/proc`
         * CPU of the app, surfaceflinger and system_server, the rails, and the gallery's `frames=`
         * lines.
         */
        val EIGHT = ArmPlan(
            tag = "8",
            outputDir = "/sdcard/Download/framebind-probe8",
            armMs = 40_000L,
            passes = listOf(EIGHT_FIRST, EIGHT_FIRST.reversed()),
            beforeScripts = COMPOSITOR_BEFORE,
            afterScripts = COMPOSITOR_AFTER,
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            frameStats = true,
            warmUp = WarmUp("Gfeed", WARM_UP_MS),
        )

        // The gallery's transition with the renderer's defaults, with the old blended dim
        // (`dim=blend`), without the opaque path (`opaque=0`), and the Compose twin's.
        // `GtransitionNoDepth` (`depth=0`) is no longer in the list: a fifth arm leaves about 2
        // minutes inside the 25-minute timeout, and the blended dim gives the before and after
        // of the darkened dim in one run. Its entry in `ArmProbe.APPS` stays so the arm can return.
        private val NINE_FIRST =
            listOf("Gtransition", "GtransitionBlend", "GtransitionNoOpaque", "Ctransition")

        /**
         * Probe 9: the gallery's transition with the navigator's darkened dim, with the old blended
         * dim and without the opaque path, against the Compose twin's, for the GPU cost per
         * presented frame. The four arms of [NINE_FIRST] in three passes, the
         * second backwards: 12 arms of 40 s, the transition workload of probes 5 and 8, with
         * probe 8's recording, so that the rails and the presented frames give the energy per
         * frame. 12 arms at about 75 s each take about 900 s; the 120 s warm-up, the compile of
         * the two apps and the pin step bring the run to about 1,070 s, 430 s inside the 25-minute
         * timeout (`scripts/lab-energy.sh`) and 550 s inside the default guard. A fourth pass
         * (16 arms, about 1,370 s) leaves 130 s inside the timeout and is not used.
         */
        val NINE = ArmPlan(
            tag = "9",
            outputDir = "/sdcard/Download/framebind-probe9",
            armMs = 40_000L,
            passes = listOf(NINE_FIRST, NINE_FIRST.reversed(), NINE_FIRST),
            beforeScripts = COMPOSITOR_BEFORE,
            afterScripts = COMPOSITOR_AFTER,
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            frameStats = true,
            warmUp = WarmUp("Gtransition", WARM_UP_MS),
        )

        private val ELEVEN_FIRST = List(3) { listOf("Gtransition", "Ctransition") }.flatten()

        /**
         * Probe 11: the transition's GPU energy per push-and-pop cycle, the gallery's against the
         * Compose twin's. The workload, the scripts, the frame stats and the 40 s windows are
         * probe 9's; the arms are only `Gtransition` and `Ctransition`, taking turns six times
         * each: G, C, G, C, G, C, then C, G, C, G, C, G, so neither app always runs first. 12 arms
         * of about 75 s with the 120 s warm-up come to about the length of probe 9's run, inside
         * the same 25-minute timeout (`scripts/lab-energy.sh`, which also turns Test Lab's screen
         * recording off for this probe). Each arm's cycles are the `flings=` line of its meta file.
         */
        val ELEVEN = ArmPlan(
            tag = "11",
            outputDir = "/sdcard/Download/framebind-probe11",
            armMs = 40_000L,
            passes = listOf(ELEVEN_FIRST, ELEVEN_FIRST.reversed()),
            beforeScripts = COMPOSITOR_BEFORE,
            afterScripts = COMPOSITOR_AFTER,
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            frameStats = true,
            warmUp = WarmUp("Gtransition", WARM_UP_MS),
        )

        private val SIX_ARMS = listOf("rest", "S6", "S6r", "S6p")

        /**
         * Probe 6: resting screens with no input: the List page (still), S6 (the feed with a
         * spinner), S6 with runs and no depth, and with stage 3's partial redraw too. Three
         * passes, each starting one arm later than the one before: 12 arms.
         */
        val SIX = ArmPlan(
            tag = "6",
            outputDir = "/sdcard/Download/framebind-probe6",
            armMs = ARM_MS,
            passes = List(3) { pass -> SIX_ARMS.drop(pass) + SIX_ARMS.take(pass) },
            beforeScripts = SNAPSHOT_BEFORE,
            afterScripts = SNAPSHOT_AFTER,
            extraVars = mapOf("SKIP_WM_SIZE" to "1"),
            warmUp = WarmUp("rest", WARM_UP_MS),
        )
    }
}
