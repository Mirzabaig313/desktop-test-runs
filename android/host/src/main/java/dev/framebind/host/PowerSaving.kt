package dev.framebind.host

import android.app.ActivityManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.PowerManager

/**
 * Whether the UI should use less power: the battery saver is on, or the device has little memory.
 * UI thread only.
 */
object PowerSaving {
    fun combine(powerSaveMode: Boolean, lowRamDevice: Boolean): Boolean =
        powerSaveMode || lowRamDevice

    fun read(context: Context): Boolean {
        val power = context.getSystemService(PowerManager::class.java)
        val activity = context.getSystemService(ActivityManager::class.java)
        return combine(power?.isPowerSaveMode == true, activity?.isLowRamDevice == true)
    }

    /**
     * Calls [onChange] when the battery saver goes on or off. Returns the receiver for
     * [unregister].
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
            // Before Android 13 there is no such flag. Only the system can send this broadcast.
            context.registerReceiver(receiver, filter)
        }
        return receiver
    }

    fun unregister(context: Context, receiver: BroadcastReceiver) {
        context.unregisterReceiver(receiver)
    }
}
