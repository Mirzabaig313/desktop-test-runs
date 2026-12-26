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
 * The system clipboard for the UI's copy and paste requests. UI thread only.
 *
 * A sensitive copy (a revealed password) is marked `EXTRA_IS_SENSITIVE`, so the system keeps
 * it out of previews, and is cleared after 60 s, but only while the clipboard still holds that
 * same clip: something the user copied since stays. The clip is recognised by its
 * `ClipDescription.getTimestamp()`, never by reading its text back. Below API 33 a sensitive
 * copy is refused ([ClipClearPolicy.copyAllowed]).
 *
 * Rust asks for the clear (a request with the copy's serial), but its timer runs only in drawn
 * frames, and the cached-app freezer stops timers in the background. So the clear is also
 * posted here, [clearExpired] catches one that came due while the app could not run it, and an
 * inexact alarm ([SystemClearAlarm]) starts [ClipClearReceiver] after 60 s even in a process
 * that was frozen or killed. Android lets only the focused app read the clipboard, so a clear
 * from the background cannot check the timestamp and clears blindly ([ClipClearPolicy]). A
 * phone that limits clipboard writes to the foreground refuses that clear without an error,
 * so the clip stays pending after a blind clear and [clearExpired] with focus checks it.
 * [clearExpired] does not clear blind: on resume the window has no focus yet.
 */
object Clipboard {
    /**
     * How long a sensitive copy stays on the clipboard; the twin of Rust's `SENSITIVE_CLIP_MS` in
     * core.
     */
    internal const val SENSITIVE_CLEAR_MS = 60_000L

    private val handler = Handler(Looper.getMainLooper())
    private var policy: ClipClearPolicy? = null

    /** The one policy of this process, made at the first use (its state is in memory only). */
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
     * Puts `text` on the clipboard. False when the system refused it: a clip too large for a
     * binder transaction (a long note, select all) throws, as `TextView` also finds, and a
     * sensitive copy below API 33 is refused ([ClipClearPolicy.copyAllowed]). A cut deletes its
     * text only after a true (`nativeCopied`), and a refused sensitive copy records nothing to
     * clear. A plain copy or cut that the clipboard took ends the wait for an earlier secret's
     * clear ([ClipClearPolicy.copyTaken]): the secret's clip is gone, and a clear now would
     * delete this text.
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
        // The system stamps its own copy of the clip, so the time is read back from it. A
        // copy comes from a tap in the app, which has the focus, so the read is allowed. A
        // plain copy needs no stamp: it only ends the wait for an earlier secret's clear.
        val stamp = if (sensitive) manager.primaryClipDescription?.timestamp ?: 0L else 0L
        policy(app).copyTaken(sensitive, serial, stamp)
        if (sensitive) handler.postDelayed({ clearIfOurs(app, serial) }, SENSITIVE_CLEAR_MS)
        return true
    }

    /**
     * Clears the clipboard if it still holds the sensitive clip from the copy with `serial`;
     * blind when the clipboard cannot be read now (the app is in the background), and then
     * the clip stays pending until a focused [clearExpired] has read the clipboard.
     */
    fun clearIfOurs(context: Context, serial: Long) = policy(context).clearIfOurs(serial)

    /**
     * On resume (`windowFocused` false) and window focus (true): clears a sensitive clip of
     * ours whose 60 s have passed.
     */
    fun clearExpired(context: Context, windowFocused: Boolean) =
        policy(context).clearExpired(windowFocused)

    /** [ClipClearReceiver]: the alarm's clear, from the clip timestamp its intent carries. */
    internal fun clearFromAlarm(context: Context, timestamp: Long) =
        policy(context).clearFromAlarm(timestamp)

    /** What a paste finds on the clipboard. */
    sealed interface Paste {
        /** Every item's text, joined with newlines. */
        class Text(val text: String) : Paste

        /** No clip, no text in it, or a clipboard the app cannot read now (not focused). */
        data object Empty : Paste

        /**
         * A clip that cannot come across: over [MAX_PASTE_UNITS], too large for the system to
         * hand over (the read throws), one whose content providers did not answer in time, or
         * one asked for while an earlier provider still has not.
         */
        data object Refused : Paste
    }

    /**
     * The longest paste, in UTF-16 units: `framebind-host`'s `utf16::MAX_TEXT_UNITS` (1 MiB of
     * UTF-16), past which Rust refuses a paste whole. Keep the two equal. Reading stops as soon
     * as a clip passes it, so a huge clip is never read in full.
     */
    private const val MAX_PASTE_UNITS = 512 * 1024

    /** How long a paste waits for the clip's content providers before it is refused. */
    private const val READ_TIMEOUT_S = 2L

    private const val READ_BUFFER = 8 * 1024

    /** The `clip-reader` thread's executor ([newClipReader]), made at the first URI paste. */
    private val reader: ExecutorService by lazy { newClipReader() }

    /**
     * True from a read's start until its thread is out of it. Not `Future.isDone`, which turns
     * true on `cancel` while the thread may still be inside the provider.
     */
    private val reading = AtomicBoolean(false)

    /**
     * The clipboard's text for a paste, as Android's `TextView` takes it: every item's text,
     * joined with a newline. An item's own text comes first; an item with only a content URI
     * gets the URI's text, read here within the budget, because `coerceToText` reads all of
     * it, and pastes an exception's message when the read fails; anything else is coerced to
     * text (`ClipData.Item.coerceToText`: its intent written out).
     *
     * A clip with no URI to read is joined on the UI thread. One that has one is joined on the
     * [reader] thread, and the UI thread waits at most [READ_TIMEOUT_S]: a slow or hostile
     * provider is cut off (its open is cancelled, its descriptor closed) and the paste refused.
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
        // Whoever sets `started` clears `reading`, exactly once: the read when it runs, or the
        // timeout when the read never started (a task cancelled in the queue never runs).
        val started = AtomicBoolean(false)
        val task = try {
            reader.submit(readTask(started, reading) { join(app, clip, read) })
        } catch (e: RejectedExecutionException) {
            reading.set(false)
            return Paste.Refused
        }
        // On timeout or interrupt the read is cut off; `reading` is cleared here when it never
        // started.
        return awaitPaste(task, READ_TIMEOUT_S) {
            read.cancel()
            task.cancel(true)
            if (started.compareAndSet(false, true)) reading.set(false)
        }
    }

    /** Whether `item`'s text must be read from its content URI (it has no text of its own). */
    private fun readsUri(item: ClipData.Item): Boolean = item.text == null && item.uri != null

    /**
     * One read's cancellation: the provider's open ([signal]) and the descriptor it gave, so
     * the UI thread can cut a read off from outside.
     */
    private class UriRead {
        val signal = CancellationSignal()
        val open = AtomicReference<AssetFileDescriptor?>(null)

        fun cancel() {
            signal.cancel()
            // A blocked read ends when its descriptor goes.
            closeQuietly(open.getAndSet(null))
        }
    }

    /** [text]'s items, joined within [MAX_PASTE_UNITS] (the newlines count). */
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
     * `uri`'s text, as `coerceToText` reads it (`openTypedAssetFileDescriptor` for any text
     * type, as UTF-8), but bounded: reading stops one buffer past `budget` units, and the
     * caller then refuses the paste. A URI that cannot be opened as text (none offered, not
     * allowed, or the provider throws) gives what `coerceToText` gives: nothing for a
     * `content:`, `android.resource:` or `file:` URI, the URI written out for any other. A read
     * that fails gives null (the item is left out), never the exception's text.
     */
    private fun readUri(context: Context, uri: Uri, budget: Int, read: UriRead): String? {
        val descriptor = try {
            context.contentResolver.openTypedAssetFileDescriptor(uri, "text/*", null, read.signal)
        } catch (e: FileNotFoundException) {
            null
        } catch (e: RuntimeException) {
            // SecurityException, a provider's own failure, or the open cancelled.
            null
        } ?: return uriAsText(uri)
        read.open.set(descriptor)
        try {
            // Cut off while the provider was opening it: nobody waits for this read any more.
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

    /** `coerceToText`'s answer for a URI it could not open as text. */
    private fun uriAsText(uri: Uri): String = when (uri.scheme) {
        ContentResolver.SCHEME_CONTENT,
        ContentResolver.SCHEME_ANDROID_RESOURCE,
        ContentResolver.SCHEME_FILE,
        -> ""
        else -> uri.toString()
    }

    /** Closes `d`; a failure to close changes nothing for a paste that is over either way. */
    private fun closeQuietly(d: AssetFileDescriptor?) {
        try {
            d?.close()
        } catch (e: IOException) {
            // Already closed, or the provider is gone: nothing left to release.
        }
    }
}

/** The system clipboard as [ClipClearPolicy] uses it. */
private class SystemClipboardAccess(context: Context) : ClipboardAccess {
    private val manager = context.getSystemService(ClipboardManager::class.java)

    override fun readTimestamp(): Long? = manager?.primaryClipDescription?.timestamp

    override fun clear() {
        manager?.clearPrimaryClip()
    }
}

/** How long the idle `clip-reader` thread waits for another read before it ends. */
internal const val READER_KEEP_ALIVE_MS = 10_000L

/** Reads waiting for the `clip-reader` thread; `Clipboard`'s `reading` lets one in at a time. */
internal const val MAX_QUEUED_READS = 1

/**
 * The executor of the one `clip-reader` thread that reads clips' content URIs (a daemon). It
 * has no thread until a read is queued, and its thread ends once idle for
 * [READER_KEEP_ALIVE_MS]; the next read makes a new one. A read stuck in a provider that never
 * answers keeps the thread until the provider returns or its descriptor is closed, and every
 * paste that needs a read meanwhile is refused at once, so stuck reads never add threads.
 */
internal fun newClipReader(): ThreadPoolExecutor = ThreadPoolExecutor(
    0,
    1,
    READER_KEEP_ALIVE_MS,
    TimeUnit.MILLISECONDS,
    ArrayBlockingQueue(MAX_QUEUED_READS),
) { r -> Thread(r, "clip-reader").apply { isDaemon = true } }

/**
 * The read task on `clip-reader`: [read], unless the UI thread's timeout claimed [started]
 * first (the paste is refused and the read never starts); [reading] is cleared as it ends.
 *
 * A `VirtualMachineError` from [read] goes to the thread's uncaught-exception handler, then to
 * the future. The handler is told whether or not the UI thread still waits: its timeout can
 * cancel the future after this catch and before the future takes the error, and then the
 * future drops it. When the UI thread does read it, [awaitPaste] rethrows it too; either
 * report ends the process.
 */
internal fun readTask(
    started: AtomicBoolean,
    reading: AtomicBoolean,
    read: () -> Clipboard.Paste,
): Callable<Clipboard.Paste> = Callable {
    // Started after the timeout: the timeout cleared `reading` already, and a later paste may
    // hold it now.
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
 * UI thread: the paste [task] reads, waiting at most [timeoutS] seconds. On timeout, and when
 * the wait is interrupted (the flag is set again for the caller), [cutOff] ends the read and
 * the paste is refused. A read that failed is refused too, except for a `VirtualMachineError`
 * (out of memory, stack overflow), which is rethrown here.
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
    // An item failed in a way the read does not expect: refused, with the usual buzz.
    Clipboard.Paste.Refused
}

/** [awaitPaste] gave up on [task]: cuts the read off and refuses the paste. */
private fun refuseCutOff(task: Future<Clipboard.Paste>, cutOff: () -> Unit): Clipboard.Paste {
    cutOff()
    // A read that ended between the wait and the cut-off is not cancelled, and its error has
    // no other reader here.
    if (task.isDone && !task.isCancelled) {
        try {
            task.get()
        } catch (failed: ExecutionException) {
            rethrowIfFatal(failed)
        } catch (e: InterruptedException) {
            // A done future does not wait; kept for the caller all the same.
            Thread.currentThread().interrupt()
        }
    }
    return Clipboard.Paste.Refused
}

/** Rethrows [e]'s cause when it is a `VirtualMachineError` (out of memory, stack overflow). */
private fun rethrowIfFatal(e: ExecutionException) {
    val cause = e.cause
    if (cause is VirtualMachineError) throw cause
}
