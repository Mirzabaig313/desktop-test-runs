package dev.framebind.plugin.demo

import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The demo plugin's Kotlin half, channel `framebind.demo`. The Rust crate `framebind-plugin-demo`
 * documents the methods and the event.
 *
 * Runs on the main thread, so nothing is locked. It keeps the channel's limits itself, so a reply
 * never fails Rust's checks. Method 4 shows a plugin that needs a permission.
 */
class DemoPlugin internal constructor(
    private val posting: Posting,
    /** A unit test sets another API level. */
    private val sdkLevel: Int = Build.VERSION.SDK_INT,
) : Plugin {
    constructor() : this(MainLooperPosting())

    /** Where delayed work runs, so that tests can run it by hand. Main thread only. */
    internal interface Posting {
        fun post(delayMs: Long, block: Runnable)

        fun remove(block: Runnable)
    }

    private class MainLooperPosting : Posting {
        // Lazy: android.jar's stubs refuse a `Handler` on the JVM.
        private val handler by lazy { Handler(Looper.getMainLooper()) }

        override fun post(delayMs: Long, block: Runnable) {
            handler.postDelayed(block, delayMs)
        }

        override fun remove(block: Runnable) = handler.removeCallbacks(block)
    }

    override val channel = CHANNEL
    override val runsOnMain = true
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private var host: PluginHost? = null

    private val slowReplies = HashMap<Long, Runnable>()

    private var seconds = 0L
    private val tick = object : Runnable {
        override fun run() {
            seconds += 1
            host?.emit(EVENT_TICK, MessageWriter().u64(seconds).finish())
            posting.post(TICK_MILLIS, this)
        }
    }

    override fun onAttach(host: PluginHost) {
        this.host = host
    }

    override fun onDetach() {
        stopTicking()
        slowReplies.values.forEach(posting::remove)
        slowReplies.clear()
        host = null
    }

    override fun onCall(call: PluginCall) {
        when (call.method) {
            METHOD_DEVICE_INFO -> deviceInfo(call)
            METHOD_FAIL -> call.error(7, "demo failure")
            METHOD_SLOW -> slow(call)
            METHOD_NOTIFICATIONS_ACCESS -> notificationsAccess(call)
            else -> call.unknownMethod()
        }
    }

    override fun onCancel(callId: Long) {
        slowReplies.remove(callId)?.let(posting::remove)
    }

    override fun onListen() {
        stopTicking()
        seconds = 0
        posting.post(TICK_MILLIS, tick)
    }

    override fun onUnlisten() = stopTicking()

    private fun stopTicking() = posting.remove(tick)

    private fun deviceInfo(call: PluginCall) {
        val activity = host?.activity ?: return call.error(1, "detached")
        val reply = MessageWriter()
            .str(capped(Build.MODEL ?: ""))
            .str(capped(Build.VERSION.RELEASE ?: ""))
            .str(capped(versionName(activity.packageManager, activity.packageName)))
            .finish()
        call.reply(reply)
    }

    private fun versionName(pm: PackageManager, packageName: String): String {
        val info = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.getPackageInfo(packageName, 0)
            }
        } catch (e: PackageManager.NameNotFoundException) {
            return ""
        }
        return info.versionName ?: ""
    }

    /**
     * Cuts [s] to [MAX_STRING_BYTES] of UTF-8 without splitting a surrogate pair. Rust refuses
     * longer strings.
     */
    private fun capped(s: String): String {
        var bytes = 0
        var end = 0
        while (end < s.length) {
            val cp = s.codePointAt(end)
            val size = when {
                cp < 0x80 -> 1
                cp < 0x800 -> 2
                cp < 0x10000 -> 3
                else -> 4
            }
            if (bytes + size > MAX_STRING_BYTES) break
            bytes += size
            end += Character.charCount(cp)
        }
        return s.substring(0, end)
    }

    private fun slow(call: PluginCall) {
        val millis = try {
            MessageReader(call.payload).run { u32().also { finish() } }
        } catch (e: DecodeException) {
            return call.badMessage()
        }
        if (millis > MAX_SLOW_MILLIS) return call.badMessage()
        val reply = Runnable {
            slowReplies.remove(call.id)
            call.reply()
        }
        slowReplies[call.id] = reply
        posting.post(millis, reply)
    }

    /**
     * Method 4: payload `bool ask`, reply one byte, a [PermissionState] code. With `ask`, the
     * system's dialog is shown first if one is needed.
     */
    private fun notificationsAccess(call: PluginCall) {
        val ask = try {
            MessageReader(call.payload).run { bool().also { finish() } }
        } catch (e: DecodeException) {
            return call.badMessage()
        }
        val host = host ?: return call.error(1, "detached")
        if (sdkLevel < RUNTIME_PERMISSION_API) {
            // The permission does not exist there, and notifications post without it.
            return call.reply(stateReply(PermissionState.GRANTED))
        }
        if (!ask) return call.reply(stateReply(host.permissionState(POST_NOTIFICATIONS)))
        host.requestPermissionState(POST_NOTIFICATIONS) { state -> call.reply(stateReply(state)) }
    }

    private fun stateReply(state: Int) = MessageWriter().u8(state).finish()

    companion object {
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = "framebind.demo"

        const val MAX_MESSAGE_BYTES = 1 shl 20

        const val SENSITIVE = false

        private const val METHOD_DEVICE_INFO = 1
        private const val METHOD_FAIL = 2
        private const val METHOD_SLOW = 3
        private const val METHOD_NOTIFICATIONS_ACCESS = 4

        /** A runtime permission from API 33. */
        private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
        private const val RUNTIME_PERMISSION_API = 33
        private const val EVENT_TICK = 1
        private const val MAX_SLOW_MILLIS = 10_000L
        private const val TICK_MILLIS = 1_000L
        private const val MAX_STRING_BYTES = 256
    }
}
