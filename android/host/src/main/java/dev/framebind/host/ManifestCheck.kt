package dev.framebind.host

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.Build

/**
 * Debuggable builds only: fails the start when the manifest misses what [HostActivity] relies
 * on (see its class comment). A store build skips the check; nothing is logged either way.
 */
internal object ManifestCheck {
    /**
     * A change of size alone recreates an activity that does not handle these, in its old
     * window.
     */
    private const val RESIZE_CONFIG_CHANGES = ActivityInfo.CONFIG_ORIENTATION or
        ActivityInfo.CONFIG_SCREEN_SIZE or ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE or
        ActivityInfo.CONFIG_SCREEN_LAYOUT

    /**
     * Checks [activity]'s manifest entry; throws `IllegalStateException` naming what is
     * missing.
     */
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
