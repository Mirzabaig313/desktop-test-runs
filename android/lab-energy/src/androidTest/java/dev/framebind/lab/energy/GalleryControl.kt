package dev.framebind.lab.energy

import android.app.ActivityManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent

/**
 * Starts activities and kills processes through the app's APIs, as the shell's `am` does not work
 * on Test Lab.
 */
internal class GalleryControl(private val appContext: Context) {

    /** Returns the exception's class name if it threw. */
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

    /** Kills only background processes. Returns the exception's class name on failure. */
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
