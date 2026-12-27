package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

internal data class Reply(
    val id: Long,
    val status: Int,
    val code: Int,
    val message: String?,
    val payload: ByteArray?,
)
internal data class Event(val channel: String, val event: Int, val payload: ByteArray)

/** Rust's side: a queue the pump waits on, and a record of every call into it. */
internal class FakeNative : RustPluginQueue {
    val messages = LinkedBlockingQueue<ByteArray>()
    val replies = LinkedBlockingQueue<Reply>()
    val events = LinkedBlockingQueue<Event>()
    val log: MutableList<String> = Collections.synchronizedList(mutableListOf())
    val delivers = AtomicInteger()
    val releases = AtomicInteger()
    val closes = AtomicInteger()
    /** Holds `reply` until counted down, when set. */
    @Volatile var replyGate: CountDownLatch? = null
    @Volatile var replyEntered: CountDownLatch? = null
    /** What `event` answers: whether Rust has a listener. */
    @Volatile var takesEvents = true
    /** Runs as the wait returns null (the pump is about to end). */
    @Volatile var onWaitNull: (() -> Unit)? = null
    /** The next `reply` throws instead of recording, once, when set. */
    @Volatile var replyThrowsOnce = false
    /** The next `reply` throws this very instance instead of recording, once, when set. */
    @Volatile var replyThrowable: Throwable? = null
    @Volatile private var ended = false

    /** A new queue for another bridge, with what the last one recorded gone. */
    fun reopen() {
        ended = false
        listOf(messages, replies, events).forEach { it.clear() }
        log.clear()
        releases.set(0)
    }

    private fun checkLive(what: String) {
        if (releases.get() > 0) log += "$what-after-release"
    }

    override fun wait(): ByteArray? {
        if (ended) return null
        val m = messages.take()
        if (m === CLOSED) {
            ended = true
            log += "wait-null"
            onWaitNull?.invoke()
            return null
        }
        return m
    }

    override fun reply(
        id: Long,
        status: Int,
        code: Int,
        message: String?,
        payload: ByteArray?,
    ): Boolean {
        checkLive("reply")
        log += "reply-start"
        replyEntered?.countDown()
        replyGate?.await(5, TimeUnit.SECONDS)
        if (replyThrowsOnce) {
            replyThrowsOnce = false
            throw IllegalStateException("native reply failed")
        }
        replyThrowable?.let {
            replyThrowable = null
            throw it
        }
        // Rust copies the payload.
        replies += Reply(id, status, code, message, payload?.copyOf())
        log += "reply-end"
        return true
    }

    override fun event(channel: String, event: Int, payload: ByteArray): Boolean {
        checkLive("event")
        events += Event(channel, event, payload.copyOf())
        log += "event"
        return takesEvents
    }

    override fun deliver(): Boolean {
        delivers.incrementAndGet()
        return false
    }

    override fun close() {
        checkLive("close")
        closes.incrementAndGet()
        log += "close"
        messages += CLOSED
    }

    override fun release() {
        releases.incrementAndGet()
        log += "release"
    }

    companion object {
        val CLOSED = ByteArray(0)
    }
}

internal class FakePlatform : PluginPlatform {
    val delivered = AtomicInteger()
    val permissionRequests = LinkedBlockingQueue<Pair<String, Int>>()
    val activityStarts = LinkedBlockingQueue<Pair<Intent, Int>>()

    /** The permissions the app's manifest requests, as the script sets them. */
    @Volatile var declared: Set<String> = emptySet()

    /** How many times the bridge read [declared]. */
    val declaredReads = AtomicInteger()

    /** The permissions granted now. */
    val granted: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /** The rationale each permission reads now; false when the script set none. */
    val rationale = ConcurrentHashMap<String, Boolean>()

    override val activity: Activity
        get() = throw UnsupportedOperationException("no Activity on the JVM")
    override fun delivered(frameWanted: Boolean) {
        delivered.incrementAndGet()
    }
    override fun requestPermission(permission: String, requestCode: Int) {
        permissionRequests += permission to requestCode
    }
    override fun startForResult(intent: Intent, requestCode: Int) {
        activityStarts += intent to requestCode
    }
    override fun isGranted(permission: String) = permission in granted
    override fun showsRationale(permission: String) = rationale[permission] ?: false
    override fun declaredPermissions(): Set<String> {
        declaredReads.incrementAndGet()
        return declared
    }
}

/** The host's refusal record in memory: two bridges given one stand for a restart. */
internal class FakeRefusalRecord : RefusalRecord {
    /** What the record holds. */
    val names: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /** How many times [add] or [remove] ran: each is a preferences write in production. */
    val writes = AtomicInteger()

    /** When set, [add] throws instead of recording, as a failing preferences file could. */
    @Volatile var addThrows = false

    override fun holds(permission: String) = permission in names
    override fun add(permission: String) {
        writes.incrementAndGet()
        if (addThrows) throw IllegalStateException("the record cannot be written")
        names += permission
    }
    override fun remove(permission: String) {
        writes.incrementAndGet()
        names -= permission
    }
}

/** Records each hook in `seen` (and in the fake's log, for ordering). */
internal open class TestPlugin(
    override val channel: String,
    private val log: MutableList<String>,
    override val runsOnMain: Boolean = true,
    override val maxMessage: Int = 1 shl 20,
    override val sensitive: Boolean = false,
    override val concurrency: Int = 1,
) : Plugin {
    val seen = LinkedBlockingQueue<String>()
    val calls = LinkedBlockingQueue<PluginCall>()
    @Volatile var host: PluginHost? = null
    var onCallDo: (PluginCall) -> Unit = {}

    private fun record(what: String) {
        seen += what
        log += "$what:$channel"
    }

    override fun onAttach(host: PluginHost) {
        this.host = host
        record("attach")
    }
    override fun onDetach() = record("detach")
    override fun onForeground(foreground: Boolean) = record("foreground=$foreground")
    override fun onCall(call: PluginCall) {
        calls += call
        onCallDo(call)
    }
    override fun onCancel(callId: Long) = record("cancel=$callId")
    override fun onListen() = record("listen")
    override fun onUnlisten() = record("unlisten")
}

internal fun call(
    id: Long,
    channel: String,
    method: Int,
    payload: ByteArray,
    sensitive: Boolean = false,
): ByteArray =
    MessageWriter().u8(0).u64(id).str(channel).u32(method.toLong()).bool(sensitive)
        .bytes(payload).finish()

internal fun cancel(id: Long, channel: String) = MessageWriter().u8(1).u64(id).str(channel).finish()
internal fun listen(channel: String) = MessageWriter().u8(2).str(channel).finish()
internal fun unlisten(channel: String) = MessageWriter().u8(3).str(channel).finish()
