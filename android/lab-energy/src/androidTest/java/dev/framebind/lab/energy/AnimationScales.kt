package dev.framebind.lab.energy

import android.app.Instrumentation
import android.app.UiAutomation
import android.provider.Settings

/**
 * The three global animation scales (`window_animation_scale`, `transition_animation_scale`
 * and `animator_duration_scale`). A phone with them at 0 (Test Lab's may be) makes every app that
 * follows them skip its animations, so a transition that animates in one app and jumps in another
 * measures different work. The probes record the scales, set all three to 1 for the run and
 * restore them.
 *
 * The settings are written with the shell user's permissions adopted (as [ScreenBrightness]);
 * when that does not take, the plain `settings put global` command is tried (a plain
 * `executeShellCommand`, the form that reaches the system where a script in `sh` does not).
 */
internal class AnimationScales(
    private val instrumentation: Instrumentation,
    private val automation: () -> UiAutomation,
    private val shell: ProbeShell,
) {
    /** The three scales as floats (1 is normal speed, 0 is off). */
    data class Scales(val window: Float, val transition: Float, val animator: Float) {
        /** The file lines and the log words use hundredths: `100` is a scale of 1. */
        fun hundredths() = Triple(hundredth(window), hundredth(transition), hundredth(animator))

        private fun hundredth(scale: Float) = if (scale < 0f) 0 else Math.round(scale * 100f)
    }

    private val resolver get() = instrumentation.targetContext.contentResolver

    /** Reads the scales as they are now (a missing setting reads as 1, the system's default). */
    fun read() = Scales(
        Settings.Global.getFloat(resolver, Settings.Global.WINDOW_ANIMATION_SCALE, 1f),
        Settings.Global.getFloat(resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, 1f),
        Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f),
    )

    /** Sets all three to [target]; true when a read-back gives [target] for each. */
    fun set(target: Scales): Boolean {
        if (!writeWithApi(target)) writeWithCommand(target)
        return read() == target
    }

    private fun writeWithApi(target: Scales): Boolean {
        val connection = automation()
        connection.adoptShellPermissionIdentity()
        try {
            val window = Settings.Global.putFloat(
                resolver, Settings.Global.WINDOW_ANIMATION_SCALE, target.window,
            )
            val transition = Settings.Global.putFloat(
                resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, target.transition,
            )
            val animator = Settings.Global.putFloat(
                resolver, Settings.Global.ANIMATOR_DURATION_SCALE, target.animator,
            )
            return window && transition && animator
        } catch (_: RuntimeException) {
            return false
        } finally {
            connection.dropShellPermissionIdentity()
        }
    }

    private fun writeWithCommand(target: Scales) {
        shell.runPlain("settings put global window_animation_scale ${target.window}")
        shell.runPlain("settings put global transition_animation_scale ${target.transition}")
        shell.runPlain("settings put global animator_duration_scale ${target.animator}")
    }

    companion object {
        /** All three at 1: every animation runs at normal speed. */
        val NORMAL = Scales(1f, 1f, 1f)
    }
}
