package dev.framebind.plugin.filepicker

import android.app.Activity
import android.content.Intent
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ExecutorService
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/**
 * The file picker plugin's Kotlin half, channel `framebind.file_picker`. The Rust crate
 * `framebind-plugin-file-picker` documents the wire and the error codes.
 *
 * Only a `content` URI of another app's provider is read, at most [MAX_PICKED_FILE_BYTES] whatever
 * size it reports. No persistable grant is taken. One pick runs at a time: another is answered
 * busy, also while a cancelled one's picker is still on screen.
 *
 * Threads: calls run on the bridge's background thread, the picker's result on the main thread, the
 * read on the plugin's own thread.
 *
 * Memory: a read holds at most about 64 MiB at once, while the reply array grows or is trimmed.
 *
 * Privacy: nothing is logged, and no request or file is kept in a field. The request payload and
 * every array the plugin drops are zero-filled; the host zero-fills the reply once Rust has copied
 * it. The display name and type are `String`s and cannot be wiped. The URI never reaches Rust.
 */
class FilePickerPlugin internal constructor(
    private val makeSource: (PluginHost) -> DocumentSource,
    private val makeReader: () -> ExecutorService,
    private val allocate: (Int) -> ByteArray,
    private val cap: Int,
) : Plugin {
    constructor() : this(
        { host -> AndroidDocumentSource(host.activity.applicationContext) },
        ::newReader,
        ::ByteArray,
        MAX_PICKED_FILE_BYTES,
    )

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** One per attach, so that a later activity gets a new executor. */
    private class Session(
        val host: PluginHost,
        val source: DocumentSource,
        val reader: ExecutorService,
    )

    @Volatile private var session: Session? = null

    private val active = AtomicReference<Pick?>(null)

    override fun onAttach(host: PluginHost) {
        session = Session(host, makeSource(host), makeReader())
    }

    override fun onDetach() {
        val ended = session
        session = null
        active.getAndSet(null)?.cancel()
        ended?.reader?.shutdownNow()
    }

    override fun onCall(call: PluginCall) {
        if (call.method != PICK) {
            call.payload.fill(0)
            return call.unknownMethod()
        }
        val request = try {
            RequestRead.of(call.payload)
        } finally {
            call.payload.fill(0)
        }
        when (request) {
            is RequestRead.Types -> start(call, request.types)
            RequestRead.BadType -> FilePickerErrorCode.BAD_TYPE.answer(call)
            RequestRead.Malformed -> call.badMessage()
        }
    }

    override fun onCancel(callId: Long) {
        active.get()?.takeIf { it.call.id == callId }?.cancel()
    }

    private fun start(call: PluginCall, types: List<String>) {
        val current = session ?: return FilePickerErrorCode.UNREADABLE.answer(call)
        val pick = Pick(call)
        if (!active.compareAndSet(null, pick)) return FilePickerErrorCode.BUSY.answer(call)
        // A cancel before this point found no pick to stop.
        if (pick.isCancelled) return release(pick)
        val intent = try {
            current.source.intentFor(OpenDocumentRequest(types))
        } catch (e: RuntimeException) {
            return finish(pick, FilePickerErrorCode.UNREADABLE)
        }
        current.host.startForResult(intent) { code, data -> onResult(pick, current, code, data) }
    }

    private fun onResult(pick: Pick, current: Session, code: Int, data: Intent?) {
        when {
            // Cancelled: the file is never opened.
            pick.isCancelled -> release(pick)
            code != Activity.RESULT_OK -> {
                release(pick)
                pick.call.reply(PickReply.closed())
            }
            else -> readLater(pick, current, data)
        }
    }

    private fun readLater(pick: Pick, current: Session, data: Intent?) {
        try {
            val document = current.source.documentOf(data)
                ?: return finish(pick, FilePickerErrorCode.UNREADABLE)
            val read = DocumentReader(current.source, cap, allocate)
            current.reader.execute { readAndAnswer(pick, read, document) }
        } catch (e: Throwable) {
            finish(pick, FilePickerErrorCode.UNREADABLE)
            if (e is VirtualMachineError) throw e
        }
    }

    private fun readAndAnswer(pick: Pick, read: DocumentReader, document: PickedDocument) {
        val outcome = try {
            read.read(pick, document)
        } catch (e: Throwable) {
            finish(pick, FilePickerErrorCode.UNREADABLE)
            if (e is VirtualMachineError) throw e
            return
        }
        release(pick)
        when (outcome) {
            is ReadOutcome.Picked -> pick.call.reply(outcome.reply)
            is ReadOutcome.Failed -> outcome.code.answer(pick.call)
        }
    }

    /** The slot is freed first, so that a pick right after the answer is not busy. */
    private fun finish(pick: Pick, code: FilePickerErrorCode) {
        release(pick)
        code.answer(pick.call)
    }

    /** A detach may have cleared the slot already. */
    private fun release(pick: Pick) {
        active.compareAndSet(pick, null)
    }

    companion object {
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = "framebind.file_picker"

        /**
         * [MAX_PICKED_FILE_BYTES] plus 64 KiB for the name, type and framing. As in the Rust half.
         */
        const val MAX_MESSAGE_BYTES = 33_619_968

        /** A reply holds the file's bytes and name. */
        const val SENSITIVE = true

        const val MAX_PICKED_FILE_BYTES = 33_554_432

        /** UTF-8 bytes. A longer name is cut at a character boundary. */
        const val MAX_FILE_NAME_BYTES = 1_024

        const val MAX_TYPE_BYTES = 127

        const val MAX_TYPES = 8

        internal const val PICK = 0
    }
}

/** Error codes shared with the other platform halves. No message names a file, type or URI. */
internal enum class FilePickerErrorCode(val code: Int, val message: String) {
    TOO_LARGE(1, "the file is over its cap"),

    UNREADABLE(2, "the file could not be read"),

    BAD_TYPE(3, "a file type is refused"),

    BUSY(4, "a pick is already running"),

    CANCELLED(5, "the pick was cancelled"),
    ;

    fun answer(call: PluginCall) = call.error(code, message)
}

internal const val READER_THREAD = "framebind-file-picker"

internal const val READER_KEEP_ALIVE_MS = 10_000L

/** One pick runs at a time, but its thread may still be ending when the next read arrives. */
internal const val MAX_QUEUED_READS = 1

/**
 * One daemon thread, which ends when idle. A read stuck in a provider holds it and the pick, so
 * later picks are busy and no threads pile up. There is no read deadline, since a large file may
 * take long; the app cancels. That closing the descriptor ends a blocked read is not checked on a
 * device.
 */
internal fun newReader(): ThreadPoolExecutor = ThreadPoolExecutor(
    0,
    1,
    READER_KEEP_ALIVE_MS,
    TimeUnit.MILLISECONDS,
    ArrayBlockingQueue(MAX_QUEUED_READS),
) { r -> Thread(r, READER_THREAD).apply { isDaemon = true } }
