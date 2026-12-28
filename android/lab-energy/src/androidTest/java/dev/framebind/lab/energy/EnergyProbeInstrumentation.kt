package dev.framebind.lab.energy

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle

/**
 * GPU energy probes on a Firebase Test Lab Pixel. The `probe` argument picks one ([ProbeOne],
 * [ProbeTwo], [ArmProbe], [ProbeTen], [ProbeTwelve]). Their files in
 * `/sdcard/Download/framebind-probe*` are the result, which Test Lab pulls with
 * `--directories-to-pull`.
 */
class EnergyProbeInstrumentation : Instrumentation() {

    private var probe = PROBE_ONE

    /** Argument `animations=keep` leaves the animation scales alone. */
    private var keepAnimationScales = false

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        probe = arguments?.getString(PROBE_ARGUMENT) ?: PROBE_ONE
        keepAnimationScales = arguments?.getString(ANIMATIONS_ARGUMENT) == ANIMATIONS_KEEP
        start()
    }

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
