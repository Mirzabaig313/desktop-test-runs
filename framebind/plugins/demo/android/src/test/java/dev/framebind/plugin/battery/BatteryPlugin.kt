package dev.framebind.plugin.battery

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The battery plugin's native half, on channel `com.example.battery`; its Rust half is the
 * `plugin-battery` crate, which documents the method and the event. Everything runs on the
 * main thread (the battery broadcast is delivered there too), so nothing needs locking.
 */
class BatteryPlugin : Plugin {
    override val channel = CHANNEL
    override val runsOnMain = true
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private var host: PluginHost? = null
    private var receiver: BroadcastReceiver? = null

    /** The last percent emitted, so only changes are sent; -1 before the first. */
    private var lastPercent = -1

    override fun onAttach(host: PluginHost) {
        this.host = host
    }

    override fun onDetach() {
        stopWatching()
        host = null
    }

    override fun onCall(call: PluginCall) {
        when (call.method) {
            METHOD_LEVEL -> level(call)
            else -> call.unknownMethod()
        }
    }

    override fun onListen() = startWatching()

    override fun onUnlisten() = stopWatching()

    private fun level(call: PluginCall) {
        if (call.payload.isNotEmpty()) return call.badMessage()
        val activity = host?.activity ?: return call.error(1, "detached")
        val battery = activity.getSystemService(BatteryManager::class.java)
            ?: return call.error(2, "no battery service")
        val percent = battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        if (percent !in 0..100) return call.error(3, "level unknown")
        call.reply(MessageWriter().u8(percent).bool(battery.isCharging).finish())
    }

    private fun startWatching() {
        val activity = host?.activity ?: return
        stopWatching()
        lastPercent = -1
        val r = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                if (level < 0 || scale <= 0) return
                val percent = (level * 100 / scale).coerceIn(0, 100)
                if (percent == lastPercent) return
                lastPercent = percent
                host?.emit(EVENT_LEVEL_CHANGED, MessageWriter().u8(percent).finish())
            }
        }
        val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.registerReceiver(r, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            activity.registerReceiver(r, filter)
        }
        receiver = r
    }

    private fun stopWatching() {
        val r = receiver ?: return
        receiver = null
        host?.activity?.unregisterReceiver(r)
    }

    companion object {
        /** The channel, the Rust `CHANNEL`'s; the app's generated unit test reads this constant. */
        const val CHANNEL = "com.example.battery"

        /** The Rust `Channel::max_message`. */
        const val MAX_MESSAGE_BYTES = 64

        /** The Rust half makes the channel with `Channel::plain`: it carries no secret. */
        const val SENSITIVE = false

        private const val METHOD_LEVEL = 1
        private const val EVENT_LEVEL_CHANGED = 1
    }
}
