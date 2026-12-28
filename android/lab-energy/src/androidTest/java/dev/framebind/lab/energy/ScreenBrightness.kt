package dev.framebind.lab.energy

import android.app.Instrumentation
import android.app.UiAutomation
import android.provider.Settings

/**
 * Pins brightness and the screen timeout for a run and restores them. The test writes the settings
 * with the shell's permissions, as the `settings` command fails on Test Lab.
 */
internal class ScreenBrightness(
    private val instrumentation: Instrumentation,
    private val automation: () -> UiAutomation,
) {
    /** -1 is unreadable. */
    class Saved(val mode: Int, val level: Int, val timeoutMs: Int)

    private val resolver get() = instrumentation.targetContext.contentResolver

    fun read() = Saved(
        Settings.System.getInt(resolver, Settings.System.SCREEN_BRIGHTNESS_MODE, UNREADABLE),
        Settings.System.getInt(resolver, Settings.System.SCREEN_BRIGHTNESS, UNREADABLE),
        Settings.System.getInt(resolver, Settings.System.SCREEN_OFF_TIMEOUT, UNREADABLE),
    )

    fun pin(level: Int, timeoutMs: Int): Boolean {
        val manual = Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL
        if (!write(Saved(manual, level, timeoutMs))) return false
        val now = read()
        return now.mode == manual && now.level == level && now.timeoutMs == timeoutMs
    }

    fun restore(saved: Saved): Boolean = saved.mode != UNREADABLE && saved.level != UNREADABLE &&
        saved.timeoutMs != UNREADABLE && write(saved)

    private fun write(values: Saved): Boolean {
        val connection = automation()
        connection.adoptShellPermissionIdentity()
        try {
            val mode = Settings.System.putInt(
                resolver, Settings.System.SCREEN_BRIGHTNESS_MODE, values.mode,
            )
            val level = Settings.System.putInt(
                resolver, Settings.System.SCREEN_BRIGHTNESS, values.level,
            )
            val timeout = Settings.System.putInt(
                resolver, Settings.System.SCREEN_OFF_TIMEOUT, values.timeoutMs,
            )
            return mode && level && timeout
        } catch (_: RuntimeException) {
            return false
        } finally {
            connection.dropShellPermissionIdentity()
        }
    }

    private companion object {
        const val UNREADABLE = -1
    }
}
