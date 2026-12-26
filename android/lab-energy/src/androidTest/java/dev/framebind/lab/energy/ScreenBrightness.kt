package dev.framebind.lab.energy

import android.app.Instrumentation
import android.app.UiAutomation
import android.provider.Settings

/**
 * Pins the screen to one manual brightness and a long screen-off timeout for a whole run and puts
 * the old values back. The timeout matters for arms that send no input: without it the screen
 * could switch off during the window. The shell's `settings` command is a `cmd` call and fails on
 * Test Lab, so the test writes the settings itself, with the shell user's permissions adopted for
 * the writes.
 */
internal class ScreenBrightness(
    private val instrumentation: Instrumentation,
    private val automation: () -> UiAutomation,
) {
    /** The brightness mode, level and screen-off timeout (ms) before the pin (-1: unreadable). */
    class Saved(val mode: Int, val level: Int, val timeoutMs: Int)

    private val resolver get() = instrumentation.targetContext.contentResolver

    /** Reads the current values. */
    fun read() = Saved(
        Settings.System.getInt(resolver, Settings.System.SCREEN_BRIGHTNESS_MODE, UNREADABLE),
        Settings.System.getInt(resolver, Settings.System.SCREEN_BRIGHTNESS, UNREADABLE),
        Settings.System.getInt(resolver, Settings.System.SCREEN_OFF_TIMEOUT, UNREADABLE),
    )

    /**
     * Writes manual mode, [level] (0 to 255) and [timeoutMs]; true when all three are read back
     * as written.
     */
    fun pin(level: Int, timeoutMs: Int): Boolean {
        val manual = Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL
        if (!write(Saved(manual, level, timeoutMs))) return false
        val now = read()
        return now.mode == manual && now.level == level && now.timeoutMs == timeoutMs
    }

    /** Writes the values in [saved] back; true when all the writes were accepted. */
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
