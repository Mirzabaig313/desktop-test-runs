package dev.framebind.plugin.filepicker

import android.content.ContentResolver
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.ReplyArray

/**
 * One pick in flight: its call, and the read to stop when Rust cancels it. Thread-safe: the
 * cancel runs on `plugin-control` (or the main thread at detach) while the read registers on
 * the plugin's read thread.
 */
internal class Pick(val call: PluginCall) {
    private val lock = Any()
    private var cancelled = false
    private var read: DocumentRead? = null

    /** Whether Rust cancelled the pick, or the plugin was detached with it in flight. */
    val isCancelled: Boolean get() = synchronized(lock) { cancelled } || call.isCancelled

    /** Any thread. Marks the pick cancelled and cancels its read, if one is open. */
    fun cancel() {
        val open = synchronized(lock) {
            cancelled = true
            read
        }
        open?.cancel()
    }

    /**
     * The read thread. Registers [next] for [cancel]; false when the pick was cancelled first,
     * and then [next] must not be opened.
     */
    fun attach(next: DocumentRead): Boolean = synchronized(lock) {
        if (cancelled || call.isCancelled) return false
        read = next
        true
    }
}

/** How a read ended: the reply to send, or the error code to answer. */
internal sealed class ReadOutcome {
    class Picked(val reply: ByteArray) : ReadOutcome()

    class Failed(val code: FilePickerErrorCode) : ReadOutcome()
}

/**
 * The read of a picked document, on the plugin's `framebind-file-picker` thread: the URI is
 * checked, the document opened with a cancellation signal, the size the provider reports
 * checked against [cap] before any read, and the bytes read into one reply array capped on
 * what the stream gives. Every array is zero-filled on every end but the reply handed on.
 */
internal class DocumentReader(
    private val source: DocumentSource,
    private val cap: Int,
    private val allocate: (Int) -> ByteArray,
) {
    /**
     * Reads [document] for [pick]. A refused URI, a failed open or read and any exception of
     * the provider's are [FilePickerErrorCode.UNREADABLE]; a read cut off by a cancel is
     * [FilePickerErrorCode.CANCELLED]. No exception's message goes anywhere.
     */
    fun read(pick: Pick, document: PickedDocument): ReadOutcome {
        if (!isAllowed(document)) return ReadOutcome.Failed(FilePickerErrorCode.UNREADABLE)
        val read = document.newRead()
        if (!pick.attach(read)) {
            read.close()
            return ReadOutcome.Failed(FilePickerErrorCode.CANCELLED)
        }
        try {
            return readOpened(pick, read)
        } catch (e: Exception) {
            // IOException, SecurityException, OperationCanceledException and the provider's own.
            val code = if (pick.isCancelled) {
                FilePickerErrorCode.CANCELLED
            } else {
                FilePickerErrorCode.UNREADABLE
            }
            return ReadOutcome.Failed(code)
        } finally {
            read.close()
        }
    }

    /**
     * Whether the plugin may open [document]: a `content` URI whose authority resolves to a
     * provider of another app. A provider of the app's own uid could hand back the app's own
     * private files, so it is refused, as is an authority that resolves to none.
     */
    private fun isAllowed(document: PickedDocument): Boolean {
        if (document.scheme != ContentResolver.SCHEME_CONTENT) return false
        val authority = document.authority ?: return false
        val uid = source.providerUid(authority) ?: return false
        return uid != source.appUid
    }

    private fun readOpened(pick: Pick, read: DocumentRead): ReadOutcome {
        val size = read.open()
        if (size > cap) return ReadOutcome.Failed(FilePickerErrorCode.TOO_LARGE)
        val name = read.displayName() ?: ""
        val type = FileTypes.fileType(read.mimeType())
        val reply = PickReply(name, type, size, cap, allocate)
        var handedOn = false
        try {
            val end = reply.readData(read.stream()) { pick.isCancelled }
            return when (end) {
                ReplyArray.End.DONE -> ReadOutcome.Picked(reply.take()).also { handedOn = true }
                ReplyArray.End.TOO_LARGE -> ReadOutcome.Failed(FilePickerErrorCode.TOO_LARGE)
                ReplyArray.End.STOPPED -> ReadOutcome.Failed(FilePickerErrorCode.CANCELLED)
            }
        } finally {
            if (!handedOn) reply.wipe()
        }
    }
}
