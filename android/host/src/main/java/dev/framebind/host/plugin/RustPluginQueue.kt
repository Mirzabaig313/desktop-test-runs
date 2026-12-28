package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import dev.framebind.host.RustBridge

/**
 * Rust's plugin queue, an interface so that the bridge can run in JVM tests. The functions match
 * `RustBridge.nativePlugin*`.
 */
internal interface RustPluginQueue {
    /**
     * Pump thread. Blocks for the next message. Once closed, returns the calls that still waited
     * and then null.
     */
    fun wait(): ByteArray?

    /** Any thread, inside the gate. True when [deliver] must run. */
    fun reply(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?): Boolean

    /** Any thread, inside the gate. True when [deliver] must run. */
    fun event(channel: String, event: Int, payload: ByteArray): Boolean

    /**
     * Main thread. Runs the replies and events that wait for the UI. True when a frame is wanted.
     */
    fun deliver(): Boolean

    /** Main thread. Pending calls fail, and the pump ends once it took the calls that wait. */
    fun close()

    /**
     * Frees the handle. At most once, after the pump has ended and with the gate shut and empty.
     */
    fun release()
}

/** What the bridge needs from the activity, an interface for JVM tests. */
internal interface PluginPlatform {
    val activity: Activity

    /** Main thread, after each [RustPluginQueue.deliver]. */
    fun delivered(frameWanted: Boolean)

    /** Main thread. Answer through [PluginBridge.onPermissionResult] with [requestCode]. */
    fun requestPermission(permission: String, requestCode: Int)

    /** Main thread. Answer through [PluginBridge.onActivityResult] with [requestCode]. */
    fun startForResult(intent: Intent, requestCode: Int)

    /** Any thread. */
    fun isGranted(permission: String): Boolean

    /** Main thread. `shouldShowRequestPermissionRationale`. */
    fun showsRationale(permission: String): Boolean

    /** Main thread. The permissions that the merged manifest requests. */
    fun declaredPermissions(): Set<String>
}

internal class JniRustPluginQueue(handle: Long, private val host: () -> Long) : RustPluginQueue {
    /** 0 once released. The bridge releases it only when no other use can run or start. */
    @Volatile private var handle = handle

    override fun wait(): ByteArray? {
        val h = handle
        return if (h == 0L) null else RustBridge.nativePluginWait(h)
    }

    override fun reply(
        id: Long,
        status: Int,
        code: Int,
        message: String?,
        payload: ByteArray?,
    ): Boolean {
        val h = handle
        return h != 0L && RustBridge.nativePluginReply(h, id, status, code, message, payload)
    }

    override fun event(channel: String, event: Int, payload: ByteArray): Boolean {
        val h = handle
        return h != 0L && RustBridge.nativePluginEvent(h, channel, event, payload)
    }

    override fun deliver(): Boolean {
        val host = host()
        return host != 0L && RustBridge.nativePluginDeliver(host)
    }

    override fun close() {
        val h = handle
        if (h != 0L) RustBridge.nativePluginClose(h)
    }

    override fun release() {
        val h = handle
        handle = 0L
        if (h != 0L) RustBridge.nativePluginRelease(h)
    }
}
