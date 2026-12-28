package dev.framebind.plugin.notifications

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.plugin.liveupdate.LiveUpdatePlugin
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * Both plugins as the bridge runs them for one activity: a thread each and a shared
 * `plugin-control`. [open] and [close] run on the main thread.
 */
internal class LabSession(activity: Activity, onTap: (Tap) -> Unit) {
    private val control = ScheduledThreadPoolExecutor(1)
    private val runners = listOf(NotificationsPlugin(), LiveUpdatePlugin())
        .map { PluginRunner(it, activity, control, onTap) }

    fun open() = runners.forEach(PluginRunner::attach)

    /** Waits for no call. True if a notification call was still running. */
    fun close(): Boolean {
        val isLate = runners[LabMessages.NOTICES].isRunning
        runners.forEach(PluginRunner::detach)
        control.shutdownNow()
        return isLate
    }

    fun runner(plugin: Int): PluginRunner = runners[plugin]

    fun hasEnded(waitMs: Long): Boolean = runners.all { it.hasEnded(waitMs) }
}

internal class PluginRunner(
    private val plugin: Plugin,
    override val activity: Activity,
    private val control: ScheduledThreadPoolExecutor,
    private val onTap: (Tap) -> Unit,
) : PluginHost {
    private val queue = LinkedBlockingQueue<Runnable>()
    private val calls = ThreadPoolExecutor(1, 1, 0, TimeUnit.SECONDS, queue)
    @Volatile private var isListening = false

    @Volatile var isRunning = false
        private set

    /** Rust listens shortly after its start, and so does this. */
    fun attach() {
        plugin.onAttach(this)
        control.schedule(
            {
                isListening = true
                plugin.onListen()
            },
            LISTEN_AFTER_MS, TimeUnit.MILLISECONDS,
        )
    }

    fun detach() {
        isListening = false
        val waiting = ArrayList<Runnable>()
        queue.drainTo(waiting)
        calls.shutdown()
        for (call in waiting) (call as Running).unrun()
        plugin.onDetach()
    }

    fun hasEnded(waitMs: Long): Boolean = calls.awaitTermination(waitMs, TimeUnit.MILLISECONDS)

    fun send(method: Int, payload: ByteArray): Running {
        val running = Running(method, payload)
        try {
            calls.execute(running)
        } catch (e: RejectedExecutionException) {
            running.unrun()
        }
        return running
    }

    inner class Running(method: Int, payload: ByteArray) : Runnable {
        private val returned = CountDownLatch(1)
        private val answered = CountDownLatch(1)
        @Volatile private var said = WAITING
        private val call: PluginCall =
            PluginTesting.forTest(plugin, LAST_ID.incrementAndGet(), method, payload) {
                said = wordsOf(it)
                answered.countDown()
            }

        override fun run() {
            isRunning = true
            try {
                PluginTesting.runOnCall(plugin, call)
            } finally {
                isRunning = false
                returned.countDown()
            }
        }

        fun unrun() {
            PluginTesting.unrunForTest(plugin, call)
            said = UNRUN
            returned.countDown()
            answered.countDown()
        }

        fun await(answerMs: Long): String {
            if (!returned.await(CALL_MS, TimeUnit.MILLISECONDS)) return HANGS
            answered.await(answerMs, TimeUnit.MILLISECONDS)
            return said
        }
    }

    private fun wordsOf(answer: PluginAnswer): String = when (answer) {
        is PluginAnswer.Reply -> OK + answer.payload.joinToString("") { "%02x".format(it) }
        is PluginAnswer.Error -> "error ${answer.message}"
        PluginAnswer.UnknownMethod -> "unknown method"
        PluginAnswer.BadMessage -> "bad message"
        PluginAnswer.TooLarge -> "too large"
    }

    override fun emit(event: Int, payload: ByteArray): Boolean {
        val isTaken = isListening
        if (isTaken && plugin is NotificationsPlugin) onTap(tapOf(payload))
        payload.fill(0)
        return isTaken
    }

    private fun tapOf(payload: ByteArray): Tap {
        val u32 = { at: Int ->
            (0..3).sumOf { (payload[at + it].toLong() and 0xFF) shl (8 * it) }
        }
        return Tap(u32(1).toInt(), u32(5))
    }

    override fun permissionState(permission: String): Int {
        val isGranted =
            activity.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        return if (isGranted) PermissionState.GRANTED else PermissionState.DENIED
    }

    // A dialog needs a person.
    override fun requestPermission(permission: String, result: (Boolean) -> Unit) = result(false)

    override fun requestPermissionState(permission: String, result: (Int) -> Unit) =
        result(permissionState(permission))

    override fun startForResult(intent: Intent, result: (Int, Intent?) -> Unit) =
        result(Activity.RESULT_CANCELED, null)

    /** Cancelled once the activity has ended, as the bridge's is. */
    override fun schedule(delayMs: Long, block: () -> Unit): Future<*> = try {
        control.schedule(block, delayMs, TimeUnit.MILLISECONDS)
    } catch (e: RejectedExecutionException) {
        CompletableFuture<Unit>().apply { cancel(false) }
    }

    companion object {
        const val OK = "ok "

        const val WAITING = "waiting"
        const val UNRUN = "unrun"
        const val HANGS = "hangs"
        private const val LISTEN_AFTER_MS = 200L
        private const val CALL_MS = 15_000L
        private val LAST_ID = AtomicLong()
    }
}
