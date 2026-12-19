package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.ActivityResultRequest
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.util.Collections
import java.util.concurrent.BlockingQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertTrue

/** The bound of every wait on another thread: a hang guard only (guideline 66). */
const val WAIT_S = 10L

/** The app's own uid in the fakes, and a provider uid of another app. */
const val APP_UID = 10_123
const val OTHER_UID = 10_456

/** The authority of a provider of another app, which every fake resolves to [OTHER_UID]. */
const val FOREIGN_AUTHORITY = "com.android.externalstorage.documents"

/**
 * A read of a fake document: [size] is what `open` answers as `statSize`, [data] the stream's
 * bytes, [name] and [type] the provider's display name and type. Records the thread each step
 * ran on, how many stream reads ran, and every cancel and close.
 */
internal class FakeRead(
    val size: Long,
    data: InputStream,
    private val name: String? = "file.bin",
    private val type: String? = "application/octet-stream",
    private val openFails: Exception? = null,
) : DocumentRead {
    constructor(bytes: ByteArray, name: String? = "file.bin", type: String? = "text/plain") :
        this(bytes.size.toLong(), ByteArrayInputStream(bytes), name, type)

    private val stream = CountingStream(data)

    @Volatile var openThread: String? = null
    @Volatile var nameThread: String? = null
    @Volatile var streamThread: String? = null
    val cancels = AtomicInteger()
    val closes = AtomicInteger()
    val closed = CountDownLatch(1)

    /** How many times the plugin read the stream. */
    val streamReads: Int get() = stream.reads.get()

    override fun open(): Long {
        openThread = Thread.currentThread().name
        openFails?.let { throw it }
        return size
    }

    override fun stream(): InputStream {
        streamThread = Thread.currentThread().name
        return stream
    }

    override fun displayName(): String? {
        nameThread = Thread.currentThread().name
        return name
    }

    override fun mimeType(): String? = type

    override fun cancel() {
        cancels.incrementAndGet()
        close()
    }

    override fun close() {
        closes.incrementAndGet()
        stream.close()
        closed.countDown()
    }
}

/** Counts the reads of [inner]; a read after [close] throws, as a closed descriptor's does. */
internal class CountingStream(private val inner: InputStream) : InputStream() {
    val reads = AtomicInteger()

    @Volatile private var isClosed = false

    override fun read(): Int {
        reads.incrementAndGet()
        if (isClosed) throw IOException("closed")
        return inner.read()
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        reads.incrementAndGet()
        if (isClosed) throw IOException("closed")
        return inner.read(b, off, len)
    }

    override fun close() {
        isClosed = true
        inner.close()
    }
}

/** [count] bytes of [fill], made as they are read: a file past the cap with no array behind it. */
internal class FilledStream(private var count: Long, private val fill: Byte = 0x61) :
    InputStream() {
    override fun read(): Int {
        if (count <= 0) return -1
        count--
        return fill.toInt() and 0xff
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (count <= 0) return -1
        val n = minOf(len.toLong(), count).toInt()
        b.fill(fill, off, off + n)
        count -= n
        return n
    }
}

/** A stream that blocks in `read` until [close], then throws, as a closed descriptor does. */
internal class BlockingStream : InputStream() {
    val started = CountDownLatch(1)
    private val closedLatch = CountDownLatch(1)

    override fun read(): Int = block()

    override fun read(b: ByteArray, off: Int, len: Int): Int = block()

    private fun block(): Int {
        started.countDown()
        closedLatch.await(WAIT_S, TimeUnit.SECONDS)
        throw IOException("closed")
    }

    override fun close() = closedLatch.countDown()
}

/** A picked document with a URI of [scheme] and [authority]; [newRead] hands out [read]. */
internal class FakeDocument(
    override val scheme: String? = "content",
    override val authority: String? = FOREIGN_AUTHORITY,
    private val read: FakeRead = FakeRead(ByteArray(0)),
) : PickedDocument {
    val newReads = AtomicInteger()

    override fun newRead(): DocumentRead {
        newReads.incrementAndGet()
        return read
    }
}

/**
 * The platform in the JVM tests: records each picker request and hands [document] back for any
 * result with data; [FOREIGN_AUTHORITY] resolves to [OTHER_UID], each of [uids] to its uid, and
 * any other authority to none.
 */
internal class FakeSource(
    private val document: PickedDocument? = FakeDocument(),
    private val uids: Map<String, Int> = emptyMap(),
) : DocumentSource {
    val requests: MutableList<OpenDocumentRequest> = Collections.synchronizedList(ArrayList())
    val uidAsked = AtomicInteger()
    @Volatile var uidThread: String? = null

    override val appUid = APP_UID

    /** The intent [intentFor] made last. */
    @Volatile var lastIntent: Intent? = null

    override fun intentFor(request: OpenDocumentRequest): Intent {
        requests += request
        return Intent().also { lastIntent = it }
    }

    override fun documentOf(data: Intent?): PickedDocument? = if (data == null) null else document

    override fun providerUid(authority: String): Int? {
        uidAsked.incrementAndGet()
        uidThread = Thread.currentThread().name
        if (authority == FOREIGN_AUTHORITY) return OTHER_UID
        return uids[authority]
    }
}

/** One PICK call and the answers it got. */
internal class PendingPick(val call: PluginCall, val answers: BlockingQueue<PluginAnswer>) {
    /** The call's answer, waited for with a hang guard. */
    fun answer(): PluginAnswer =
        checkNotNull(answers.poll(WAIT_S, TimeUnit.SECONDS)) { "no answer" }
}

/**
 * A plugin on [source], attached to a sensitive [TestPluginHost], with the plugin's real
 * `framebind-file-picker` executor wrapped so a test can wait for each read task to end, and
 * every array the plugin allocates recorded.
 */
internal class Harness(val source: FakeSource, cap: Int = FilePickerPlugin.MAX_PICKED_FILE_BYTES) {
    val host = TestPluginHost(sensitive = true)
    val allocated: MutableList<ByteArray> = Collections.synchronizedList(ArrayList())
    private val ended = Semaphore(0)
    private val real = newReader()
    private val reader = object : ExecutorService by real {
        override fun execute(command: Runnable) =
            real.execute {
                try {
                    command.run()
                } finally {
                    ended.release()
                }
            }
    }
    val plugin = FilePickerPlugin({ source }, { reader }, ::allocate, cap)

    init {
        plugin.onAttach(host)
    }

    private fun allocate(size: Int): ByteArray = ByteArray(size).also { allocated += it }

    /** Runs a PICK with [payload] through the plugin, as the bridge would. */
    fun call(payload: ByteArray, id: Long = 1, method: Int = FilePickerPlugin.PICK): PendingPick {
        val answers = LinkedBlockingQueue<PluginAnswer>()
        val call = PluginTesting.forTest(plugin, id, method, payload) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        return PendingPick(call, answers)
    }

    /** Runs a PICK offering [types]. */
    fun pick(types: List<String> = emptyList(), id: Long = 1) = call(requestOf(types), id)

    /** The picker the plugin started, waited for with a hang guard. */
    fun picker(): ActivityResultRequest =
        checkNotNull(host.activityResultRequests.poll(WAIT_S, TimeUnit.SECONDS)) { "no picker" }

    /** Whether a picker was started that the test has not taken. */
    fun pickerStarted(): Boolean = host.activityResultRequests.isNotEmpty()

    /** Waits for the plugin's read task to end. */
    fun awaitReadEnd() = assertTrue("read ended", ended.tryAcquire(WAIT_S, TimeUnit.SECONDS))

    /** Picks [types], answers the picker with a document, and returns the call's answer. */
    fun pickAndRead(types: List<String> = emptyList()): PluginAnswer {
        val pending = pick(types)
        picker().answer(RESULT_OK, Intent())
        awaitReadEnd()
        return pending.answer()
    }

    companion object {
        /** `Activity.RESULT_OK` and `RESULT_CANCELED`. */
        const val RESULT_OK = -1
        const val RESULT_CANCELED = 0
    }
}

/** A PICK request offering [types], written field by field as the wire header says. */
fun requestOf(types: List<String>, version: Int = 1): ByteArray {
    val w = MessageWriter().u8(version).listLen(types.size)
    for (t in types) w.str(t)
    return w.finish()
}

/** The fields of a picked reply. */
class Picked(val name: String, val type: String, val data: ByteArray)

/** Reads a picked reply strictly; throws on anything else. */
fun pickedOf(answer: PluginAnswer): Picked {
    val reply = answer as? PluginAnswer.Reply ?: error("not a reply: $answer")
    val r = MessageReader(reply.payload)
    check(r.u8() == 1) { "version" }
    check(r.u8() == 1) { "not picked" }
    val name = r.str()
    val type = r.str()
    val size = r.u32()
    val data = r.bytes()
    r.finish()
    check(size == data.size.toLong()) { "size field" }
    return Picked(name, type, data)
}

/** The code of a plugin error answer. */
fun codeOf(answer: PluginAnswer): Int =
    (answer as? PluginAnswer.Error ?: error("not an error: $answer")).code

/** Whether every byte of [bytes] is zero. */
fun isZero(bytes: ByteArray): Boolean = bytes.all { it.toInt() == 0 }
