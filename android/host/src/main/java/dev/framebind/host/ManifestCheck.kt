package dev.framebind.host

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.Build

/**
 * Fails the start of a debuggable build when the manifest misses what [HostActivity] needs. A
 * release build skips the check.
 */
internal object ManifestCheck {
    /** A change of size recreates an activity that does not handle all of these. */
    private const val RESIZE_CONFIG_CHANGES = ActivityInfo.CONFIG_ORIENTATION or
        ActivityInfo.CONFIG_SCREEN_SIZE or ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE or
        ActivityInfo.CONFIG_SCREEN_LAYOUT

    /** Throws `IllegalStateException` that names what is missing. */
    fun verify(activity: Activity) {
        if ((activity.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) == 0) return
        val info = activityInfo(activity)
        check((info.flags and ActivityInfo.FLAG_HARDWARE_ACCELERATED) == 0) {
            "HostActivity needs android:hardwareAccelerated=\"false\" on its activity in the " +
                "manifest"
        }
        check((info.configChanges and RESIZE_CONFIG_CHANGES) == RESIZE_CONFIG_CHANGES) {
            "HostActivity needs orientation|screenSize|smallestScreenSize|screenLayout in its " +
                "activity's android:configChanges"
        }
    }

    private fun activityInfo(activity: Activity): ActivityInfo =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.packageManager.getActivityInfo(
                activity.componentName,
                PackageManager.ComponentInfoFlags.of(0),
            )
        } else {
            @Suppress("DEPRECATION")
            activity.packageManager.getActivityInfo(activity.componentName, 0)
        }
}
