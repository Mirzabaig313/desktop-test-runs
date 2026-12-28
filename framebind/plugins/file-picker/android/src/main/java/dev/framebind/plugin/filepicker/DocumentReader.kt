package dev.framebind.plugin.filepicker

import android.content.ContentResolver
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.ReplyArray

/**
 * One pick in flight. Thread-safe: a cancel comes on `plugin-control` or the main thread while the
 * read thread registers its read.
 */
internal class Pick(val call: PluginCall) {
    private val lock = Any()
    private var cancelled = false
    private var read: DocumentRead? = null

    val isCancelled: Boolean get() = synchronized(lock) { cancelled } || call.isCancelled

    fun cancel() {
        val open = synchronized(lock) {
            cancelled = true
            read
        }
        open?.cancel()
    }

    /**
     * Registers [next] for [cancel]. False if the pick is already cancelled: [next] must not be
     * opened.
     */
    fun attach(next: DocumentRead): Boolean = synchronized(lock) {
        if (cancelled || call.isCancelled) return false
        read = next
        true
    }
}

internal sealed class ReadOutcome {
    class Picked(val reply: ByteArray) : ReadOutcome()

    class Failed(val code: FilePickerErrorCode) : ReadOutcome()
}

/**
 * Reads a picked document on the read thread. The URI is checked first and the reported size is
 * checked against [cap] before any read. Arrays are zero-filled on every end except the reply
 * handed on.
 */
internal class DocumentReader(
    private val source: DocumentSource,
    private val cap: Int,
    private val allocate: (Int) -> ByteArray,
) {
    /**
     * A cancelled read is [FilePickerErrorCode.CANCELLED], every other failure
     * [FilePickerErrorCode.UNREADABLE]. No exception message is passed on.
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
     * Only a `content` URI of another app's provider. A provider under the app's own uid could hand
     * back the app's private files.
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
