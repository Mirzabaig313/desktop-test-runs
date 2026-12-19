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
 * The file picker plugin's Kotlin half, on channel `framebind.file_picker`; its Rust half is
 * the `framebind-plugin-file-picker` crate (`plugins/file-picker/rust`), which documents the
 * method and the wire (`plugins/file-picker/wire-vectors.txt` holds both halves to one layout;
 * the error codes 1 to 5, [FilePickerErrorCode], are the same for every half). An app lists
 * `FilePickerPlugin()` in its `HostActivity`'s `plugins`; the module declares no permission.
 *
 * A [PICK] starts the system's document picker (`ACTION_OPEN_DOCUMENT` with
 * `CATEGORY_OPENABLE`, the request's types as its type or `EXTRA_MIME_TYPES`) through
 * `PluginHost.startForResult`. A closed picker answers the `closed` reply. A picked URI is
 * read only when its scheme is `content` and its authority resolves to a provider of another
 * app (code 2 otherwise); the read opens it with `ContentResolver.openFileDescriptor`, refuses a
 * reported size over [MAX_PICKED_FILE_BYTES] before reading (code 1), and reads at most that
 * many bytes whatever size was reported (code 1 at the next byte). No persistable grant is
 * requested or taken: `takePersistableUriPermission` is never called.
 *
 * One pick runs at a time, picker and read together: a PICK while one runs is answered code 4
 * ([FilePickerErrorCode.BUSY]), also when Rust has cancelled the running one while its picker
 * is still on screen. The slot frees when the picker returns and the read, if any, has ended;
 * a picker that returns for a cancelled pick frees it without opening the file. [onCancel]
 * stops a read in progress by cancelling its open and closing its descriptor.
 *
 * Threads: [runsOnMain] is false and [concurrency] 1, so [onCall] runs on the bridge's
 * `plugin-bg` thread and returns at once; the picker's result runs on the main thread, which
 * hands the read to this plugin's own `framebind-file-picker` thread ([newReader], one
 * executor per attach). [onCancel] runs on `plugin-control`, [onAttach] and [onDetach] on the
 * main thread.
 *
 * Memory: a read builds its reply in one array of up to [MAX_PICKED_FILE_BYTES] plus the name,
 * the type and the framing; a growth or the trim holds two arrays for a moment, so a read holds
 * at most about 64 MiB at once, and one read runs at a time.
 *
 * Privacy: the plugin never logs, keeps no request or file in a field, and zero-fills the
 * request payload once read, every array of a read that ends without a reply, and each array a
 * growth or the trim leaves; the host zero-fills the reply array once Rust copied it (the
 * channel is sensitive). The display name and the type come from the platform as `String`s,
 * which cannot be wiped; the URI never reaches Rust. Every error message is a fixed sentence.
 */
class FilePickerPlugin internal constructor(
    private val makeSource: (PluginHost) -> DocumentSource,
    private val makeReader: () -> ExecutorService,
    private val allocate: (Int) -> ByteArray,
    private val cap: Int,
) : Plugin {
    /** The plugin on the phone's document picker and content providers. */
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

    /**
     * What `onAttach` made: the host, the platform and the read thread's executor, so a plugin
     * listed again by a later activity gets a new executor in place of the one shut down.
     */
    private class Session(
        val host: PluginHost,
        val source: DocumentSource,
        val reader: ExecutorService,
    )

    @Volatile private var session: Session? = null

    /** The one pick in flight; null when none runs. */
    private val active = AtomicReference<Pick?>(null)

    /** Main thread. */
    override fun onAttach(host: PluginHost) {
        session = Session(host, makeSource(host), makeReader())
    }

    /** Main thread. Stops a read in progress and the read thread; results never come after. */
    override fun onDetach() {
        val ended = session
        session = null
        active.getAndSet(null)?.cancel()
        ended?.reader?.shutdownNow()
    }

    /** `plugin-bg`. Reads the request, then starts the picker; the answer comes later. */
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

    /** `plugin-control`. Stops the pick [callId] names, if it is the one in flight. */
    override fun onCancel(callId: Long) {
        active.get()?.takeIf { it.call.id == callId }?.cancel()
    }

    private fun start(call: PluginCall, types: List<String>) {
        val current = session ?: return FilePickerErrorCode.UNREADABLE.answer(call)
        val pick = Pick(call)
        if (!active.compareAndSet(null, pick)) return FilePickerErrorCode.BUSY.answer(call)
        // A cancel that came before the registration found no pick to stop.
        if (pick.isCancelled) return release(pick)
        val intent = try {
            current.source.intentFor(OpenDocumentRequest(types))
        } catch (e: RuntimeException) {
            return finish(pick, FilePickerErrorCode.UNREADABLE)
        }
        current.host.startForResult(intent) { code, data -> onResult(pick, current, code, data) }
    }

    /** Main thread: the picker returned. */
    private fun onResult(pick: Pick, current: Session, code: Int, data: Intent?) {
        when {
            // Nobody waits for the file: it is never opened.
            pick.isCancelled -> release(pick)
            code != Activity.RESULT_OK -> {
                release(pick)
                pick.call.reply(PickReply.closed())
            }
            else -> readLater(pick, current, data)
        }
    }

    /** Main thread. Hands the picked document to the read thread. */
    private fun readLater(pick: Pick, current: Session, data: Intent?) {
        try {
            val document = current.source.documentOf(data)
                ?: return finish(pick, FilePickerErrorCode.UNREADABLE)
            val read = DocumentReader(current.source, cap, allocate)
            current.reader.execute { readAndAnswer(pick, read, document) }
        } catch (e: Throwable) {
            // A refused hand-off (the plugin detached) or the platform's own failure.
            finish(pick, FilePickerErrorCode.UNREADABLE)
            if (e is VirtualMachineError) throw e
        }
    }

    /** `framebind-file-picker`. Reads, frees the slot, then answers. */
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

    /** Frees the slot, then answers [code]: a pick right after the answer is never busy. */
    private fun finish(pick: Pick, code: FilePickerErrorCode) {
        release(pick)
        code.answer(pick.call)
    }

    /** Frees the slot if [pick] still holds it (a detach may have cleared it). */
    private fun release(pick: Pick) {
        active.compareAndSet(pick, null)
    }

    companion object {
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = "framebind.file_picker"

        /**
         * The largest message either way: [MAX_PICKED_FILE_BYTES] plus 64 KiB for the name, the
         * type and the framing. Rust twin `MAX_MESSAGE_BYTES`, the channel's `max_message`.
         */
        const val MAX_MESSAGE_BYTES = 33_619_968

        /** The Rust `Channel::sensitive`: a reply holds the file's bytes and name. */
        const val SENSITIVE = true

        /** The largest picked file, 32 MiB. Rust twin `MAX_PICKED_FILE_BYTES`. */
        const val MAX_PICKED_FILE_BYTES = 33_554_432

        /**
         * The longest file name in a reply, in bytes of UTF-8; a longer display name is cut at
         * a character boundary. Rust twin `MAX_FILE_NAME_BYTES`.
         */
        const val MAX_FILE_NAME_BYTES = 1_024

        /** The longest type, in bytes, in a request or a reply. Rust twin `MAX_TYPE_BYTES`. */
        const val MAX_TYPE_BYTES = 127

        /** The most types a request may offer. Rust twin `MAX_TYPES`. */
        const val MAX_TYPES = 8

        /** The channel's one method: show the picker and answer with the file. Rust twin `PICK`. */
        internal const val PICK = 0
    }
}

/**
 * The error codes a PICK is answered with in place of a reply, the same for every platform
 * half (`plugins/file-picker/wire-vectors.txt`). Rust twin `wire::ErrorCode`. Each [message] is
 * a fixed sentence that names no file, type or URI.
 */
internal enum class FilePickerErrorCode(val code: Int, val message: String) {
    /** The file is over [FilePickerPlugin.MAX_PICKED_FILE_BYTES]. */
    TOO_LARGE(1, "the file is over its cap"),

    /** The URI was refused, or the file could not be opened or read. */
    UNREADABLE(2, "the file could not be read"),

    /** The request holds a type outside the grammar or its limits. */
    BAD_TYPE(3, "a file type is refused"),

    /** A pick is already running. */
    BUSY(4, "a pick is already running"),

    /** The call was cancelled while the file was read. */
    CANCELLED(5, "the pick was cancelled"),
    ;

    /** Answers [call] with this code and its message. */
    fun answer(call: PluginCall) = call.error(code, message)
}

/** The name of the plugin's read thread. */
internal const val READER_THREAD = "framebind-file-picker"

/** How long the idle read thread waits for another read before it ends. */
internal const val READER_KEEP_ALIVE_MS = 10_000L

/**
 * Reads waiting for the read thread: one, since one pick runs at a time (a read whose slot was
 * just freed may still be ending when the next one is handed over).
 */
internal const val MAX_QUEUED_READS = 1

/**
 * The executor of the plugin's one read thread (a daemon). It has no thread until a read is
 * handed to it, and its thread ends once idle for [READER_KEEP_ALIVE_MS]. A read stuck in a
 * provider holds the thread and the plugin's one pick, so a stuck read never adds threads, and
 * every pick meanwhile is answered busy (code 4), also after Rust cancels the stuck one. A
 * cancel closes the descriptor, which ends a blocked read (unverified on a device), and cancels
 * the open, which a provider may ignore; until the provider returns, the pick stays busy. There
 * is no read deadline, since an honest provider may take long for a large file: the app's
 * cancel token is the way out. A hand-off past the queue
 * throws `RejectedExecutionException` (the default policy), which the plugin answers code 2.
 */
internal fun newReader(): ThreadPoolExecutor = ThreadPoolExecutor(
    0,
    1,
    READER_KEEP_ALIVE_MS,
    TimeUnit.MILLISECONDS,
    ArrayBlockingQueue(MAX_QUEUED_READS),
) { r -> Thread(r, READER_THREAD).apply { isDaemon = true } }
