package dev.framebind.lab.energy

internal enum class ArmKind(val metaName: String) {
    LIST_FLINGS("fling"),

    FEED_FLINGS("feed"),

    /** Opens and closes a dialog every 4 s. The island arms use this too. */
    SHEETS("sheets"),

    /** Pushes a page and goes back every 4 s. */
    TRANSITION("transition"),

    LIST_REST("rest"),

    SPINNER_REST("s6"),

    /** The probe's empty activity: the floor of the rails. */
    FLOOR("floor"),
}

/** One app of the A/B. [open] is the string extra the twins read at start. */
internal class ArmApp(
    val packageName: String,
    val activity: String,
    val property: String,
    val kind: ArmKind,
    val openExtra: String? = null,
)

/**
 * An unmeasured arm first, running [label]'s workload: a run's first arm reads high for every app.
 */
internal class WarmUp(val label: String, val ms: Long)

/** The arms of a probe and the scripts around each window. Each pass lists arm labels. */
internal class ArmPlan(
    val tag: String,
    val outputDir: String,
    val armMs: Long,
    val passes: List<List<String>>,
    val beforeScripts: List<String>,
    val afterScripts: List<String>,
    val extraVars: Map<String, String>,
    /** Run before the apps are stopped. */
    val armStartScripts: List<String> = emptyList(),
    /** Whether the gallery logs `frames=`. */
    val frameStats: Boolean = false,
    val warmUp: WarmUp? = null,
    /** No new arm starts after this: the Test Lab timeout less one arm. */
    val maxTestMs: Long = DEFAULT_MAX_TEST_MS,
) {
    companion object {
        private const val ARM_MS = 60_000L

        /** For a 30 minute timeout. */
        private const val DEFAULT_MAX_TEST_MS = 27 * 60_000L

        /** A run's first two minutes read high in CPU power. */
        private const val WARM_UP_MS = 120_000L

        /** The gallery against the twins. */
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

        /** Where the CPU power goes. The second pass runs backwards, so no app is always early. */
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
            warmUp = WarmUp("G", WARM_UP_MS),
        )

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

        // The island dialog has no Flutter twin.
        private val FIVE_FIRST = fiveScreen("feed") + fiveScreen("sheets") +
            listOf("Gisland", "Cisland") + fiveScreen("transition")

        /**
         * Feed, sheets and transition. The 40 s window lets 22 arms fit in the timeout (35 minutes,
         * see `scripts/lab-energy.sh`).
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

        /** Why S6 and S7 cost as much as drawing every refresh. */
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
         * What the compositor does per presented frame of each app's layer, on the feed and
         * transition screens.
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

        // `GtransitionNoDepth` is left out: a fifth arm does not fit the 25 minute timeout.
        private val NINE_FIRST =
            listOf("Gtransition", "GtransitionBlend", "GtransitionNoOpaque", "Ctransition")

        /**
         * GPU cost per presented frame of the transition. Three passes of 12 arms; a fourth would
         * nearly fill the timeout.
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
         * GPU energy per push-and-pop cycle: the two apps take turns, so neither is always first.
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

        /** Resting screens without input. Each pass starts one arm later. */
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
