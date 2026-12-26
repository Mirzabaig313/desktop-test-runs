package dev.framebind.lab.energy

import android.app.ActivityManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent

/**
 * Starts activities and ends the gallery's process through the test's own APIs, which work on
 * Test Lab where the shell's `am` does not. The calls go through the app's context (the lab
 * app declares the gallery in `<queries>`, so Android 11's package visibility lets it start it).
 */
internal class GalleryControl(private val appContext: Context) {

    /**
     * Starts the activity [className] of [packageName] in a new task, with the string extras
     * [extras] (the twins read `open` at activity start). Returns null when the system accepted
     * the call, or the exception's class name when it threw.
     */
    fun startActivity(
        packageName: String,
        className: String,
        extras: Map<String, String> = emptyMap(),
    ): String? {
        val intent = Intent()
            .setComponent(ComponentName(packageName, className))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        extras.forEach { (key, value) -> intent.putExtra(key, value) }
        try {
            appContext.startActivity(intent)
            return null
        } catch (e: RuntimeException) {
            return e.javaClass.name
        }
    }

    /**
     * `ActivityManager.killBackgroundProcesses` for [packageName]: it ends the package's
     * processes that are not in the foreground, and needs the normal permission
     * `KILL_BACKGROUND_PROCESSES`. Returns null on success, or the exception's class name.
     */
    fun killBackground(packageName: String): String? {
        try {
            appContext.getSystemService(ActivityManager::class.java)
                .killBackgroundProcesses(packageName)
            return null
        } catch (e: RuntimeException) {
            return e.javaClass.name
        }
    }
}
