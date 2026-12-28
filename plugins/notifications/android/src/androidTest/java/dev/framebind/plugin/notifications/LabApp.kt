package dev.framebind.plugin.notifications

import android.app.Activity
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class LabActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        LabProcess.created(this)
    }

    override fun onResume() {
        super.onResume()
        LabProcess.isResumed = true
    }

    override fun onPause() {
        LabProcess.isResumed = false
        super.onPause()
    }

    override fun onDestroy() {
        LabProcess.destroyed(this)
        super.onDestroy()
    }
}

/** Lasts as long as the process. */
internal object LabProcess {
    private val lock = Any()
    private var activity: Activity? = null
    private var session: LabSession? = null
    private val closed = ArrayList<LabSession>()
    private val taps = ArrayList<Tap>()
    private var creations = 0

    @Volatile var isResumed = false

    fun created(by: Activity) {
        synchronized(lock) { creations++ }
        begin(by)
    }

    /** A replaced activity has nothing left to close. */
    fun destroyed(by: Activity) {
        if (synchronized(lock) { activity !== by }) return
        end(synchronized(lock) { session.also { session = null } })
        synchronized(lock) { activity = null }
    }

    private fun begin(by: Activity) {
        val new = LabSession(by) { tap -> synchronized(lock) { taps += tap } }
        new.open()
        val old = synchronized(lock) { session.also { session = new; activity = by } }
        end(old)
    }

    private fun end(old: LabSession?): Boolean {
        val isLate = old?.close() ?: return false
        synchronized(lock) { closed += old }
        return isLate
    }

    /**
     * Ends the plugins of one activity and starts the next, in either order, as Android does both.
     * True if a call of the old one was still running.
     */
    fun restart(isNewFirst: Boolean): Boolean {
        val here = synchronized(lock) { activity } ?: return false
        val old = synchronized(lock) { session.also { session = null } }
        if (!isNewFirst) return end(old).also { begin(here) }
        begin(here)
        return end(old)
    }

    fun haveEnded(waitMs: Long): Boolean {
        val all = synchronized(lock) { closed.toList().also { closed.clear() } }
        return all.all { it.hasEnded(waitMs) }
    }

    fun current(): LabSession? = synchronized(lock) { session }

    fun finish() = synchronized(lock) { activity }?.finish()

    fun describe(): Bundle = synchronized(lock) {
        Bundle().apply {
            putInt(LabApp.PID, Process.myPid())
            putInt(LabApp.CREATIONS, creations)
            putBoolean(LabApp.IS_OPEN, session != null)
            putBoolean(LabApp.IS_RESUMED, isResumed)
            putLongArray(
                LabApp.TAPS, taps.flatMap { listOf(it.id.toLong(), it.place) }.toLongArray(),
            )
        }
    }
}

/** The instrumentation's way into the app's process. Offers no data and logs nothing. */
class LabApp : ContentProvider() {
    override fun onCreate() = true

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle = when (method) {
        STATE -> LabProcess.describe()
        SEND -> send(checkNotNull(extras))
        RESTART -> answer(onMain { LabProcess.restart(arg == NEW_FIRST) })
        ENDED -> answer(LabProcess.haveEnded(ENDED_MS))
        FINISH -> answer(onMain { LabProcess.finish(); true })
        else -> {
            Process.killProcess(Process.myPid())
            Bundle()
        }
    }

    /** Calls run one after another, none waited for at first. */
    private fun send(extras: Bundle): Bundle {
        val session = LabProcess.current()
        val plugins = checkNotNull(extras.getIntArray(PLUGINS))
        val methods = checkNotNull(extras.getIntArray(METHODS))
        val waitMs = extras.getLong(WAIT)
        val running = plugins.indices.map { at ->
            val payload = checkNotNull(extras.getByteArray(PAYLOAD + at))
            session?.runner(plugins[at])?.send(methods[at], payload)
        }
        val said = running.map {
            when {
                it == null -> "no activity"
                waitMs == SENT_ONLY -> PluginRunner.WAITING
                else -> it.await(waitMs)
            }
        }
        return Bundle().apply { putStringArray(ANSWERS, said.toTypedArray()) }
    }

    private fun answer(value: Boolean) = Bundle().apply { putBoolean(ANSWER, value) }

    private fun onMain(work: () -> Boolean): Boolean {
        var result = false
        val done = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post {
            result = work()
            done.countDown()
        }
        val isDone = done.await(ENDED_MS, TimeUnit.MILLISECONDS)
        if (!isDone) throw IllegalStateException("the main thread hangs")
        return result
    }

    override fun query(
        uri: Uri,
        projection: Array<String>?,
        selection: String?,
        selectionArgs: Array<String>?,
        sortOrder: String?,
    ): Cursor? = null

    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = 0
    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<String>?,
    ) = 0

    companion object {
        const val STATE = "state"
        const val SEND = "send"
        const val RESTART = "restart"
        const val ENDED = "ended"
        const val FINISH = "finish"
        const val KILL = "kill"
        const val NEW_FIRST = "new-first"

        const val PID = "pid"
        const val CREATIONS = "creations"
        const val IS_OPEN = "open"
        const val IS_RESUMED = "resumed"
        const val TAPS = "taps"
        const val PLUGINS = "plugins"
        const val METHODS = "methods"
        const val PAYLOAD = "payload"
        const val WAIT = "wait"
        const val ANSWER = "answer"
        const val ANSWERS = "answers"

        const val SENT_ONLY = -1L
        private const val ENDED_MS = 10_000L

        /** An unstable client: a stable one would kill the caller along with the app's process. */
        fun ask(context: Context, method: String, arg: String?, extras: Bundle?): Bundle {
            val uri = Uri.parse("content://${context.packageName}.lab")
            val resolver = context.contentResolver
            val client = checkNotNull(resolver.acquireUnstableContentProviderClient(uri))
            return client.use { checkNotNull(it.call(method, arg, extras)) }
        }
    }
}
