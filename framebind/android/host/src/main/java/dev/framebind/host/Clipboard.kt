package dev.framebind.host

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.content.res.AssetFileDescriptor
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStreamReader
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Future
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * The system clipboard, for the UI's copies and pastes. UI thread only.
 *
 * A sensitive copy is hidden from previews and cleared after 60 s, but only while the clipboard
 * still holds that clip, which its timestamp tells. Below API 33 it is refused.
 *
 * Rust asks for the clear too, but its timers run only while frames are drawn. So a handler, an
 * alarm ([ClipClearReceiver], for a frozen or killed process) and [clearExpired] on return clear as
 * well.
 *
 * Android lets only the focused app read the clipboard, so a clear from the background cannot check
 * the timestamp and clears whatever is there. Some phones ignore such a clear without an error, so
 * [clearExpired] checks again.
 */
object Clipboard {
    /** The twin of `SENSITIVE_CLIP_MS` in `framebind-core`. */
    internal const val SENSITIVE_CLEAR_MS = 60_000L

    private val handler = Handler(Looper.getMainLooper())
    private var policy: ClipClearPolicy? = null

    private fun policy(context: Context): ClipClearPolicy = policy ?: run {
        val app = context.applicationContext
        ClipClearPolicy(
            SystemClipboardAccess(app),
            SystemClearAlarm(app),
            SystemClock::elapsedRealtime,
            SENSITIVE_CLEAR_MS,
        ).also { policy = it }
    }

    /**
     * Puts [text] on the clipboard. False when the clip is too large for the system, which then
     * throws, or when a sensitive copy is refused below API 33.
     */
    fun copy(context: Context, text: String, sensitive: Boolean, serial: Long): Boolean {
        if (!ClipClearPolicy.copyAllowed(sensitive, Build.VERSION.SDK_INT)) return false
        val app = context.applicationContext
        val manager = app.getSystemService(ClipboardManager::class.java) ?: return false
        val clip = ClipData.newPlainText("", text)
        if (sensitive) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            }
        }
        try {
            manager.setPrimaryClip(clip)
        } catch (e: RuntimeException) {
            return false
        }
        // The system stamps its own copy of the clip, so the time is read back from it. The app has
        // the focus here, since a copy comes from a tap.
        val stamp = if (sensitive) manager.primaryClipDescription?.timestamp ?: 0L else 0L
        policy(app).copyTaken(sensitive, serial, stamp)
        if (sensitive) handler.postDelayed({ clearIfOurs(app, serial) }, SENSITIVE_CLEAR_MS)
        return true
    }

    /**
     * Clears the clipboard if it still holds the sensitive clip of the copy [serial]. In the
     * background it clears without that check, and the clip stays pending for [clearExpired].
     */
    fun clearIfOurs(context: Context, serial: Long) = policy(context).clearIfOurs(serial)

    /**
     * Clears a sensitive clip whose 60 s have passed. Called on resume, still without the focus,
     * and again when the window has it.
     */
    fun clearExpired(context: Context, windowFocused: Boolean) =
        policy(context).clearExpired(windowFocused)

    internal fun clearFromAlarm(context: Context, timestamp: Long) =
        policy(context).clearFromAlarm(timestamp)

    sealed interface Paste {
        /** Every item's text, joined with newlines. */
        class Text(val text: String) : Paste

        /** No clip, no text in it, or a clipboard that the app cannot read now. */
        data object Empty : Paste

        /**
         * A clip over [MAX_PASTE_UNITS], one that the system could not hand over, or one whose
         * content provider did not answer in time or has not answered an earlier paste yet.
         */
        data object Refused : Paste
    }

    /**
     * In UTF-16 units: 1 MiB. Equal to `utf16::MAX_TEXT_UNITS` in `framebind-host`, over which Rust
     * refuses a paste.
     */
    private const val MAX_PASTE_UNITS = 512 * 1024

    /** How long the UI thread waits for the clip's content provider. */
    private const val READ_TIMEOUT_S = 2L

    private const val READ_BUFFER = 8 * 1024

    private val reader: ExecutorService by lazy { newClipReader() }

    /**
     * True until the reading thread has left the provider. `Future.isDone` is true right after a
     * `cancel`, while the thread may still be inside.
     */
    private val reading = AtomicBoolean(false)

    /**
     * The clipboard's text, joined as Android's `TextView` does it. An item with only a content URI
     * is read here and not by `coerceToText`, which has no size limit and answers a failed read
     * with the exception's message.
     *
     * Such a read runs on the [reader] thread, and the UI thread waits at most [READ_TIMEOUT_S]. A
     * provider that is slower is cut off and the paste refused.
     */
    fun text(context: Context): Paste {
        val app = context.applicationContext
        val manager = app.getSystemService(ClipboardManager::class.java) ?: return Paste.Empty
        val clip = try {
            manager.primaryClip
        } catch (e: RuntimeException) {
            return Paste.Refused
        } ?: return Paste.Empty
        val needsRead = (0 until clip.itemCount).any { readsUri(clip.getItemAt(it)) }
        if (!needsRead) return join(app, clip, null)
        if (!reading.compareAndSet(false, true)) return Paste.Refused
        val read = UriRead()
        // Whoever sets `started` clears `reading`: the read when it runs, or the timeout when it
        // never started.
        val started = AtomicBoolean(false)
        val task = try {
            reader.submit(readTask(started, reading) { join(app, clip, read) })
        } catch (e: RejectedExecutionException) {
            reading.set(false)
            return Paste.Refused
        }
        return awaitPaste(task, READ_TIMEOUT_S) {
            read.cancel()
            task.cancel(true)
            if (started.compareAndSet(false, true)) reading.set(false)
        }
    }

    private fun readsUri(item: ClipData.Item): Boolean = item.text == null && item.uri != null

    /** Lets the UI thread cut a read off: the provider's open, and the descriptor it gave. */
    private class UriRead {
        val signal = CancellationSignal()
        val open = AtomicReference<AssetFileDescriptor?>(null)

        fun cancel() {
            signal.cancel()
            // A blocked read ends when its descriptor is closed.
            closeQuietly(open.getAndSet(null))
        }
    }

    /** The newlines count towards [MAX_PASTE_UNITS]. */
    private fun join(context: Context, clip: ClipData, read: UriRead?): Paste {
        val out = StringBuilder()
        var items = 0
        for (i in 0 until clip.itemCount) {
            if (read?.signal?.isCanceled == true) return Paste.Refused
            val item = clip.getItemAt(i)
            val budget = MAX_PASTE_UNITS - out.length - (if (items > 0) 1 else 0)
            if (budget < 0) return Paste.Refused
            val uri = item.uri
            val text = if (read != null && uri != null && readsUri(item)) {
                readUri(context, uri, budget, read)
            } else {
                item.coerceToText(context)
            } ?: continue
            if (text.length > budget) return Paste.Refused
            if (items > 0) out.append('\n')
            out.append(text)
            items++
        }
        return if (items == 0) Paste.Empty else Paste.Text(out.toString())
    }

    /**
     * The text at [uri], as `coerceToText` reads it. Stops one buffer past [budget], and the caller
     * then refuses the paste. Null when the read fails, which leaves the item out.
     */
    private fun readUri(context: Context, uri: Uri, budget: Int, read: UriRead): String? {
        val descriptor = try {
            context.contentResolver.openTypedAssetFileDescriptor(uri, "text/*", null, read.signal)
        } catch (e: FileNotFoundException) {
            null
        } catch (e: RuntimeException) {
            // SecurityException, a failure of the provider, or a cancelled open.
            null
        } ?: return uriAsText(uri)
        read.open.set(descriptor)
        try {
            // Cut off while the provider opened it.
            if (read.signal.isCanceled) return null
            return InputStreamReader(descriptor.createInputStream(), Charsets.UTF_8).use { reader ->
                val out = StringBuilder()
                val buffer = CharArray(READ_BUFFER)
                while (out.length <= budget && !read.signal.isCanceled) {
                    val n = reader.read(buffer)
                    if (n < 0) break
                    out.append(buffer, 0, n)
                }
                out.toString()
            }
        } catch (e: IOException) {
            return null
        } finally {
            read.open.compareAndSet(descriptor, null)
            closeQuietly(descriptor)
        }
    }

    /** What `coerceToText` answers for a URI that it cannot open as text. */
    private fun uriAsText(uri: Uri): String = when (uri.scheme) {
        ContentResolver.SCHEME_CONTENT,
        ContentResolver.SCHEME_ANDROID_RESOURCE,
        ContentResolver.SCHEME_FILE,
        -> ""
        else -> uri.toString()
    }

    private fun closeQuietly(d: AssetFileDescriptor?) {
        try {
            d?.close()
        } catch (e: IOException) {
            // Already closed, or the provider is gone.
        }
    }
}

private class SystemClipboardAccess(context: Context) : ClipboardAccess {
    private val manager = context.getSystemService(ClipboardManager::class.java)

    override fun readTimestamp(): Long? = manager?.primaryClipDescription?.timestamp

    override fun clear() {
        manager?.clearPrimaryClip()
    }
}

/** How long the idle `clip-reader` thread lives. */
internal const val READER_KEEP_ALIVE_MS = 10_000L

/** `Clipboard.reading` lets in one read at a time. */
internal const val MAX_QUEUED_READS = 1

/**
 * Runs at most one `clip-reader` thread, which ends when idle. A provider that never answers keeps
 * it busy, and pastes that need a read are refused meanwhile, so stuck reads never add threads.
 */
internal fun newClipReader(): ThreadPoolExecutor = ThreadPoolExecutor(
    0,
    1,
    READER_KEEP_ALIVE_MS,
    TimeUnit.MILLISECONDS,
    ArrayBlockingQueue(MAX_QUEUED_READS),
) { r -> Thread(r, "clip-reader").apply { isDaemon = true } }

/**
 * The read on `clip-reader`. It does not run when the UI thread's timeout set [started] first.
 *
 * A `VirtualMachineError` also goes to the thread's uncaught-exception handler, because the future
 * drops the error when the timeout cancels it at the same moment.
 */
internal fun readTask(
    started: AtomicBoolean,
    reading: AtomicBoolean,
    read: () -> Clipboard.Paste,
): Callable<Clipboard.Paste> = Callable {
    // The timeout cleared `reading` already, and a later paste may hold it now.
    if (!started.compareAndSet(false, true)) return@Callable Clipboard.Paste.Refused
    try {
        read()
    } catch (e: VirtualMachineError) {
        val thread = Thread.currentThread()
        thread.uncaughtExceptionHandler?.uncaughtException(thread, e)
        throw e
    } finally {
        reading.set(false)
    }
}

/**
 * Waits at most [timeoutS] seconds for [task] on the UI thread. After that, or when interrupted,
 * [cutOff] ends the read and the paste is refused, as it is when the read failed. A
 * `VirtualMachineError` is rethrown.
 */
internal fun awaitPaste(
    task: Future<Clipboard.Paste>,
    timeoutS: Long,
    cutOff: () -> Unit,
): Clipboard.Paste = try {
    task.get(timeoutS, TimeUnit.SECONDS)
} catch (e: TimeoutException) {
    refuseCutOff(task, cutOff)
} catch (e: InterruptedException) {
    Thread.currentThread().interrupt()
    refuseCutOff(task, cutOff)
} catch (e: ExecutionException) {
    rethrowIfFatal(e)
    Clipboard.Paste.Refused
}

private fun refuseCutOff(task: Future<Clipboard.Paste>, cutOff: () -> Unit): Clipboard.Paste {
    cutOff()
    // A read that ended just before the cut-off is not cancelled, and nothing else reads its error.
    if (task.isDone && !task.isCancelled) {
        try {
            task.get()
        } catch (failed: ExecutionException) {
            rethrowIfFatal(failed)
        } catch (e: InterruptedException) {
            // A done future does not wait. The caller still gets the flag.
            Thread.currentThread().interrupt()
        }
    }
    return Clipboard.Paste.Refused
}

private fun rethrowIfFatal(e: ExecutionException) {
    val cause = e.cause
    if (cause is VirtualMachineError) throw cause
}
