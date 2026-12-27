package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import dev.framebind.host.RustBridge

/**
 * Rust's plugin queue as the Kotlin half sees it, behind an interface so the bridge runs on the
 * JVM in tests. Production is [JniRustPluginQueue], which calls it through JNI; the methods
 * match `RustBridge.nativePlugin*`, whose KDoc holds their contracts.
 */
internal interface RustPluginQueue {
    /**
     * Pump thread only. Blocks for the next message; once closed, each call that still waited, then
     * null, and null from then on.
     */
    fun wait(): ByteArray?

    /** Any thread, inside the gate. True when [deliver] must run on the main thread. */
    fun reply(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?): Boolean

    /** Any thread, inside the gate. True when [deliver] must run on the main thread. */
    fun event(channel: String, event: Int, payload: ByteArray): Boolean

    /** Main thread. Runs the UI-side replies and events; true when a frame is wanted. */
    fun deliver(): Boolean

    /** Main thread. Has the pump take the calls that wait and then end; fails pending calls. */
    fun close()

    /**
     * Frees the handle; called at most once, after the pump ended and with the gate shut and
     * empty.
     */
    fun release()
}

/** The activity's side, behind an interface so the bridge needs no Android object in tests. */
internal interface PluginPlatform {
    val activity: Activity

    /** Main thread, after each [RustPluginQueue.deliver]: schedules the frame it asked for. */
    fun delivered(frameWanted: Boolean)

    /** Main thread. Answer through [PluginBridge.onPermissionResult] with [requestCode]. */
    fun requestPermission(permission: String, requestCode: Int)

    /** Main thread. Answer through [PluginBridge.onActivityResult] with [requestCode]. */
    fun startForResult(intent: Intent, requestCode: Int)

    /** Any thread. Whether runtime [permission] is granted now (`checkSelfPermission`). */
    fun isGranted(permission: String): Boolean

    /** Main thread. `shouldShowRequestPermissionRationale` for [permission]. */
    fun showsRationale(permission: String): Boolean

    /** Main thread, once as the bridge starts. The permissions the merged manifest requests. */
    fun declaredPermissions(): Set<String>
}

/** [RustPluginQueue] over `RustBridge`, with the plugin handle and the activity's [host]. */
internal class JniRustPluginQueue(handle: Long, private val host: () -> Long) : RustPluginQueue {
    /**
     * The plugin handle, 0 once released (as `nativePluginRelease`'s KDoc asks). The bridge
     * releases it only after the pump has ended and with its gate shut and empty, so no other
     * use is running or can start: zeroing it races with nothing. Every use checks it anyway,
     * so a released handle never reaches Rust. A leaked handle (see
     * [PluginBridge.shutdown]) is never released, so never zeroed.
     */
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
