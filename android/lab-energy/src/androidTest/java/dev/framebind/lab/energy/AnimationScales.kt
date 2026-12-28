package dev.framebind.lab.energy

import android.app.Instrumentation
import android.app.UiAutomation
import android.provider.Settings

/**
 * The three global animation scales. At 0, as a lab phone may have them, apps skip animations and
 * the two apps would do different work. Written with the shell's permissions adopted, else with
 * `settings put`.
 */
internal class AnimationScales(
    private val instrumentation: Instrumentation,
    private val automation: () -> UiAutomation,
    private val shell: ProbeShell,
) {
    /** 1 is normal speed, 0 is off. */
    data class Scales(val window: Float, val transition: Float, val animator: Float) {
        /** 100 is a scale of 1. */
        fun hundredths() = Triple(hundredth(window), hundredth(transition), hundredth(animator))

        private fun hundredth(scale: Float) = if (scale < 0f) 0 else Math.round(scale * 100f)
    }

    private val resolver get() = instrumentation.targetContext.contentResolver

    /** A missing setting reads as 1. */
    fun read() = Scales(
        Settings.Global.getFloat(resolver, Settings.Global.WINDOW_ANIMATION_SCALE, 1f),
        Settings.Global.getFloat(resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, 1f),
        Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f),
    )

    /** True if a read-back confirms all three. */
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
        val NORMAL = Scales(1f, 1f, 1f)
    }
}
