package dev.framebind.lab.energy

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle

/**
 * The probes for GPU energy on a Pixel in Firebase Test Lab. It targets this module's own
 * package, so it can reach the gallery (installed beside it with `--additional-apks`).
 *
 * Probe 1 (the default) runs each step's shell script with the shell user's rights
 * ([ProbeShell]); probe 2 (instrumentation argument `probe=2`, which gcloud's
 * `--environment-variables probe=2` passes) tries the routes probe 1 showed to work: Perfetto,
 * the framework's `powerstats` service, and the test's own APIs for starting the gallery, input
 * and process kills ([ProbeTwo]); probe 3 (`probe=3`) is the energy A/B of the gallery against
 * the Compose and Flutter twins, and probe 4 (`probe=4`) the same arms plus a floor, a rest arm
 * and the gallery's card feed, with the CPU time of the threads ([ArmProbe]); probe 5 runs the
 * heavy screens (feed, sheets, transition) in the gallery and the twins, and probe 6 resting
 * screens with no input (the List page and three variants of S6); probe 7 asks why S6 and S7 cost
 * as much as drawing every refresh (the gallery's own frame counts, the compositor's, and a
 * thread-history trace that starts before the gallery); probe 8 counts what the compositor does
 * per presented frame of each app's own layer on the feed and transition screens; probe 9 runs
 * the transition screen in the gallery with and without its depth path and its opaque path and
 * in the Compose twin, for the GPU energy per presented frame; probe 10 asks which Perfetto sources
 * (input events, binder transactions, the `aidl` atrace category) reach a trace while a live update
 * is started and advanced, in the gallery and the Compose twin ([ProbeTen]); probe 11 runs probe
 * 9's transition workload in the gallery and the Compose twin in turn, for the GPU energy per
 * push-and-pop cycle (Test Lab's screen recording is switched off by the command, not here); probe
 * 12 is the Live Updates measure in the same two apps: 20 rounds of a Start tap and an Advance tap
 * each, a trace per round ([ProbeTwelve]). The outputs of the steps are files in
 * `/sdcard/Download/framebind-probe/` and the same folder with the probe's number, which Test Lab
 * pulls with `--directories-to-pull /sdcard/Download`; they are the result. See [ProbeRunner] for
 * the reporting and the logging.
 */
class EnergyProbeInstrumentation : Instrumentation() {

    private var probe = PROBE_ONE

    /** Argument `animations=keep`: the arm probes leave the animation scales as they are. */
    private var keepAnimationScales = false

    /** Runs on the main thread: reads the probe choice, starts the thread that runs [onStart]. */
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        probe = arguments?.getString(PROBE_ARGUMENT) ?: PROBE_ONE
        keepAnimationScales = arguments?.getString(ANIMATIONS_ARGUMENT) == ANIMATIONS_KEEP
        start()
    }

    /** Runs on the instrumentation's own thread; blocks for the length of the probe. */
    override fun onStart() {
        super.onStart()
        val automation = AutomationSwitch(this)
        val shell = ProbeShell { automation.current }
        val assets = ProbeAssets(context)
        val runner = ProbeRunner(this)
        val keep = keepAnimationScales
        val (cases, cleanup) = when (probe) {
            PROBE_TWO -> ProbeTwo(this, shell, assets).let { it.cases() to it::cleanup }
            PROBE_THREE ->
                ArmProbe(this, shell, assets, automation, ArmPlan.THREE, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_FOUR ->
                ArmProbe(this, shell, assets, automation, ArmPlan.FOUR, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_FIVE ->
                ArmProbe(this, shell, assets, automation, ArmPlan.FIVE, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_SIX ->
                ArmProbe(this, shell, assets, automation, ArmPlan.SIX, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_SEVEN ->
                ArmProbe(this, shell, assets, automation, ArmPlan.SEVEN, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_EIGHT ->
                ArmProbe(this, shell, assets, automation, ArmPlan.EIGHT, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_NINE ->
                ArmProbe(this, shell, assets, automation, ArmPlan.NINE, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_TEN -> ProbeTen(this, shell, assets, automation).let { it.cases() to it::cleanup }
            PROBE_ELEVEN ->
                ArmProbe(this, shell, assets, automation, ArmPlan.ELEVEN, keep)
                    .let { it.cases() to it::cleanup }
            PROBE_TWELVE ->
                ProbeTwelve(this, shell, assets, automation).let { it.cases() to it::cleanup }
            else -> ProbeOne(shell, assets).let { it.cases() to it::cleanup }
        }
        runner.run(cases, cleanup)
        finish(Activity.RESULT_OK, runner.resultBundle(cases.size))
    }

    private companion object {
        const val PROBE_ARGUMENT = "probe"
        const val ANIMATIONS_ARGUMENT = "animations"
        const val ANIMATIONS_KEEP = "keep"
        const val PROBE_ONE = "1"
        const val PROBE_TWO = "2"
        const val PROBE_THREE = "3"
        const val PROBE_FOUR = "4"
        const val PROBE_FIVE = "5"
        const val PROBE_SIX = "6"
        const val PROBE_SEVEN = "7"
        const val PROBE_EIGHT = "8"
        const val PROBE_NINE = "9"
        const val PROBE_TEN = "10"
        const val PROBE_ELEVEN = "11"
        const val PROBE_TWELVE = "12"
    }
}
