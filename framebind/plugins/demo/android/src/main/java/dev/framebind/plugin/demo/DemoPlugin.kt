package dev.framebind.plugin.demo

import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The demo plugin's native half, on channel `framebind.demo`; its Rust half is the
 * `framebind-plugin-demo` crate (`plugins/demo/rust`), which documents the methods and the
 * event. Everything runs on the main thread, so the pending replies and the ticker need no
 * locking.
 *
 * The native side keeps the contract's limits, so a reply never fails Rust's checks: each
 * device-info string is cut to 256 UTF-8 bytes on a character boundary, and a slow call over
 * 10 000 ms is answered with a bad message.
 *
 * The slow replies and the tick are posted through [posting]: the main looper in the app, a
 * manual queue in a unit test.
 */
class DemoPlugin internal constructor(private val posting: Posting) : Plugin {
    /** The plugin on the main looper. */
    constructor() : this(MainLooperPosting())

    /** Where the plugin's delayed work runs; main thread only. */
    internal interface Posting {
        /** Runs [block] once after [delayMs]. */
        fun post(delayMs: Long, block: Runnable)

        /** Takes [block] out if it has not run. */
        fun remove(block: Runnable)
    }

    /** [Posting] on a main-looper `Handler`. */
    private class MainLooperPosting : Posting {
        // Made at the first use: android.jar's stubs refuse a Handler on the JVM, and the
        // plugin's JVM tests that post nothing build the plugin with this default.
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

    /** Method 3's delayed replies, by call id, so a cancel can remove its own. */
    private val slowReplies = HashMap<Long, Runnable>()

    /** Seconds since Rust began listening. */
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

    /** The app's version name; empty when the package manager does not know the app. */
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
     * [s] cut to at most [MAX_STRING_BYTES] UTF-8 bytes, ending on a whole character (a
     * surrogate pair is never split), as the Rust side refuses longer strings.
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

    companion object {
        /**
         * The channel's name, the Rust `framebind_plugin_demo::CHANNEL`'s. Public constants of
         * the class are what the app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = "framebind.demo"

        /** The Rust `Channel::max_message`: the default, 1 MiB. */
        const val MAX_MESSAGE_BYTES = 1 shl 20

        /** The Rust `Channel::sensitive`: the channel is not sensitive. */
        const val SENSITIVE = false

        private const val METHOD_DEVICE_INFO = 1
        private const val METHOD_FAIL = 2
        private const val METHOD_SLOW = 3
        private const val EVENT_TICK = 1
        private const val MAX_SLOW_MILLIS = 10_000L
        private const val TICK_MILLIS = 1_000L
        private const val MAX_STRING_BYTES = 256
    }
}
