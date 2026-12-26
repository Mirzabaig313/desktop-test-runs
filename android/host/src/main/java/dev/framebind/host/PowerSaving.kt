package dev.framebind.host

import android.app.ActivityManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.PowerManager

/**
 * Whether the UI should use less (`Env::power_saving` in Rust): the system's battery saver is
 * on, or the device is of a low-memory class. Neither needs a permission. UI thread only.
 */
object PowerSaving {
    /** The decision itself: either input asks the UI to use less. */
    fun combine(powerSaveMode: Boolean, lowRamDevice: Boolean): Boolean =
        powerSaveMode || lowRamDevice

    /** Reads both inputs now. */
    fun read(context: Context): Boolean {
        val power = context.getSystemService(PowerManager::class.java)
        val activity = context.getSystemService(ActivityManager::class.java)
        return combine(power?.isPowerSaveMode == true, activity?.isLowRamDevice == true)
    }

    /**
     * Registers [onChange] for battery-saver changes, at run time (never in the manifest) and
     * not exported: the broadcast comes from the system, which reaches a not-exported receiver.
     * Returns the receiver to pass to [unregister].
     */
    fun register(context: Context, onChange: () -> Unit): BroadcastReceiver {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action == PowerManager.ACTION_POWER_SAVE_MODE_CHANGED) onChange()
            }
        }
        val filter = IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            // Before Android 13 a runtime receiver for a protected system broadcast is reachable
            // only by the system.
            context.registerReceiver(receiver, filter)
        }
        return receiver
    }

    fun unregister(context: Context, receiver: BroadcastReceiver) {
        context.unregisterReceiver(receiver)
    }
}
