package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.ProtocolException
import java.net.URL
import java.security.cert.Certificate
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.zip.GZIPInputStream
import java.util.zip.GZIPOutputStream
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLSocketFactory

/**
 * What a [FakeHttpsConnection] plays: the response, the failures and the hooks a test runs
 * inside `connect()`, the body write and the first read, where the platform's calls block.
 */
internal class Script(
    var status: Int = 200,
    var headers: Map<String, String> = emptyMap(),
    var body: ByteArray = ByteArray(0),
    /** The body as a stream, in place of [body]: a large body then costs no array of its own. */
    var source: (() -> InputStream)? = null,
    /** The `Content-Length` the connection reports; -1 is none. */
    var contentLength: Long = -1,
    /** False: `errorStream` is null, as for an error response with no body. */
    var hasErrorStream: Boolean = true,
    /** The body travels gzip-compressed and the stream undoes it, as the platform does. */
    var gzip: Boolean = false,
    /** The most bytes one read returns, so a test sees short reads. */
    var chunk: Int = Int.MAX_VALUE,
    var connectError: IOException? = null,
    /** Thrown by a read once this many body bytes were read. */
    var readError: Pair<Int, IOException>? = null,
    var writeError: IOException? = null,
    var responseError: IOException? = null,
    /** Thrown by the body stream's `close()`, after it records the close. */
    var closeError: IOException? = null,
    /** True: `connect()` returns even after a `disconnect()` during it. */
    var connectsAfterDisconnect: Boolean = false,
    var onOpen: () -> Unit = {},
    /** Runs inside `setRequestMethod`, while the plugin configures the connection. */
    var onConfigure: () -> Unit = {},
    var onConnect: () -> Unit = {},
    var onWrite: () -> Unit = {},
    var onRead: () -> Unit = {},
    /** Runs once, when the body stream first reaches its end. */
    var onEnd: () -> Unit = {},
    /** Runs inside `disconnect()`, after it is counted; a throw here leaves the count. */
    var onDisconnect: () -> Unit = {},
)

/**
 * An `HttpsURLConnection` that opens nothing: it records every setting the plugin makes and
 * plays [script]. Like the platform, it refuses a setting made after `connect()` (the base
 * class's checks), fails `connect()` when disconnected during it, and once disconnected fails a
 * write and a read. Like okhttp, a `disconnect()` before `connect()` does nothing: the engine it
 * would cancel does not exist yet, so `connect()` then runs in full.
 */
internal class FakeHttpsConnection(url: URL, val script: Script) :
    HttpsURLConnection(url) {
    val properties = ArrayList<Pair<String, String>>()
    var methodSet: String? = null
    var doOutputCalls = 0
    var fixedLength: Long? = null
    var connects = 0

    /** Counted atomically: a cancel, a watchdog or a detach disconnects from another thread. */
    private val disconnectCount = AtomicInteger()
    val disconnects: Int get() = disconnectCount.get()
    var trustCalls = 0
    var outputOpened = false
    var inputOpened = false
    var errorOpened = false
    var responseRead = false
    val output = RecordingOutput()
    val input by lazy { RecordingInput(script, this) }

    val isConnected: Boolean get() = connected

    override fun connect() {
        connects++
        val before = disconnects
        script.onConnect()
        if (disconnects > before && !script.connectsAfterDisconnect) {
            throw IOException("Canceled")
        }
        script.connectError?.let { throw it }
        connected = true
    }

    override fun disconnect() {
        disconnectCount.incrementAndGet()
        script.onDisconnect()
    }

    override fun usingProxy() = false
    override fun getCipherSuite() = "TLS_FAKE"
    override fun getLocalCertificates(): Array<Certificate>? = null
    override fun getServerCertificates(): Array<Certificate> = emptyArray()

    // The JDK refuses PATCH, which the platform accepts: record the method as given.
    override fun setRequestMethod(method: String) {
        check(!connected) { "set after connect" }
        methodSet = method
        this.method = method
        script.onConfigure()
    }

    override fun setDoOutput(dooutput: Boolean) {
        doOutputCalls++
        super.setDoOutput(dooutput)
    }

    override fun setFixedLengthStreamingMode(contentLength: Int) {
        setFixedLengthStreamingMode(contentLength.toLong())
    }

    override fun setFixedLengthStreamingMode(contentLength: Long) {
        check(!connected) { "set after connect" }
        fixedLength = contentLength
    }

    override fun setRequestProperty(key: String, value: String) {
        super.setRequestProperty(key, value)
        properties += key to value
    }

    override fun setSSLSocketFactory(sf: SSLSocketFactory?) {
        trustCalls++
    }

    override fun setHostnameVerifier(v: HostnameVerifier?) {
        trustCalls++
    }

    override fun getOutputStream(): OutputStream {
        check(connected) { "the body is written after an explicit connect" }
        if (!doOutput) throw ProtocolException("no output")
        outputOpened = true
        return output.also { it.owner = this }
    }

    override fun getResponseCode(): Int {
        check(connected) { "read after connect" }
        responseRead = true
        script.responseError?.let { throw it }
        return script.status
    }

    override fun getHeaderField(name: String): String? =
        script.headers.entries.firstOrNull { it.key.equals(name, ignoreCase = true) }?.value

    override fun getContentLengthLong(): Long = script.contentLength
    override fun getContentLength(): Int = script.contentLength.toInt()

    override fun getInputStream(): InputStream {
        inputOpened = true
        if (script.status >= 400) throw FileNotFoundException()
        return input
    }

    override fun getErrorStream(): InputStream? {
        errorOpened = true
        return if (script.status >= 400 && script.hasErrorStream) input else null
    }

    /** The body stream: records each array it fills, its close, and fails once disconnected. */
    internal class RecordingInput(
        private val script: Script,
        private val owner: FakeHttpsConnection,
    ) : InputStream() {
        private val source: InputStream =
            script.source?.invoke() ?: if (script.gzip) {
                GZIPInputStream(ByteArrayInputStream(gzipped(script.body)))
            } else {
                ByteArrayInputStream(script.body)
            }
        private var started = false
        var read = 0
            private set
        var closed = false
            private set
        val targets = ArrayList<ByteArray>()

        private fun before() {
            if (!started) {
                started = true
                script.onRead()
            }
            if (owner.disconnects > 0) throw IOException("Socket closed")
            val error = script.readError
            if (error != null && read >= error.first) throw error.second
        }

        override fun read(): Int {
            before()
            return ended(source.read()).also { if (it >= 0) read++ }
        }

        override fun read(b: ByteArray, off: Int, len: Int): Int {
            before()
            if (targets.none { it === b }) targets += b
            val limit = script.readError?.let { minOf(len, it.first - read) } ?: len
            val n = ended(source.read(b, off, minOf(limit.coerceAtLeast(1), script.chunk)))
            if (n > 0) read += n
            return n
        }

        private var atEnd = false

        private fun ended(n: Int): Int {
            if (n < 0 && !atEnd) {
                atEnd = true
                script.onEnd()
            }
            return n
        }

        override fun close() {
            closed = true
            script.closeError?.let { throw it }
        }
    }

    /** The body sink: records the arrays it is given, the bytes and its close. */
    internal class RecordingOutput : OutputStream() {
        var owner: FakeHttpsConnection? = null
        val bytes = ByteArrayOutputStream()
        val arrays = ArrayList<ByteArray>()
        var closed = false
            private set

        override fun write(b: Int) {
            owner?.let { check(it.disconnects == 0) }
            bytes.write(b)
        }

        override fun write(b: ByteArray, off: Int, len: Int) {
            val connection = owner ?: error("no connection")
            connection.script.onWrite()
            if (connection.disconnects > 0) throw IOException("Socket closed")
            connection.script.writeError?.let { throw it }
            arrays += b
            bytes.write(b, off, len)
        }

        override fun close() {
            closed = true
        }
    }

    private companion object {
        fun gzipped(bytes: ByteArray): ByteArray {
            val out = ByteArrayOutputStream()
            GZIPOutputStream(out).use { it.write(bytes) }
            return out.toByteArray()
        }
    }
}

/** A bound on each wait for another thread, only so a broken test cannot hang. */
internal const val HANG_GUARD_S = 10L

/** Whether every byte of [bytes] is zero: the check of every wipe. */
internal fun isZero(bytes: ByteArray) = bytes.all { it == 0.toByte() }

/**
 * One plugin with the real [HttpsConnector] over [FakeHttpsConnection]s, attached to a sensitive
 * [TestPluginHost]: records every connection it opens and every array the reply buffer
 * allocates, and runs calls as the bridge does. Each connection plays [scriptOf] its URL, which
 * is [script] unless a test that runs several calls gives each its own.
 */
internal class Harness(
    val script: Script = Script(),
    hosts: Set<String> = VECTOR_HOSTS,
    scheduleLimit: Int = 1_024,
    attach: Boolean = true,
    private val scriptOf: (URL) -> Script = { script },
    concurrency: Int = HttpsPlugin.DEFAULT_CONCURRENCY,
) {
    val host = TestPluginHost(sensitive = true, scheduleLimit = scheduleLimit)
    val opened: MutableList<FakeHttpsConnection> = Collections.synchronizedList(ArrayList())
    val allocated: MutableList<ByteArray> = Collections.synchronizedList(ArrayList())
    val urls: MutableList<String> = Collections.synchronizedList(ArrayList())
    val connector = HttpsConnector(
        open = { url ->
            urls += url.toExternalForm()
            val played = scriptOf(url)
            played.onOpen()
            FakeHttpsConnection(url, played).also { opened += it }
        },
        allocate = { size -> ByteArray(size).also { allocated += it } },
    )
    val plugin = HttpsPlugin(hosts, connector, concurrency).also { if (attach) it.onAttach(host) }

    /** The call [run] is running, for a hook that cancels it. */
    var call: PluginCall? = null
        private set

    /** The last payload given to [run], to check its wipe. */
    var payload: ByteArray = ByteArray(0)
        private set

    val connection: FakeHttpsConnection get() = opened.single()

    /** Runs [request] as call [id]; its one answer, or null when none was sent. */
    fun run(request: TestRequest, id: Long = 1): PluginAnswer? {
        var answer: PluginAnswer? = null
        payload = request.encode()
        val made = PluginTesting.forTest(plugin, id, HttpsPlugin.SEND, payload) { answer = it }
        call = made
        PluginTesting.runOnCall(plugin, made)
        return answer
    }

    /** What the bridge does when Rust cancels the running call: abandon, then `onCancel`. */
    fun cancel() {
        val running = call ?: error("no call")
        PluginTesting.cancelForTest(running)
        plugin.onCancel(running.id)
    }

    /** Whether every array the reply buffer allocated is zero-filled now. */
    fun everyBufferIsZero(): Boolean =
        synchronized(allocated) { allocated.all { a -> a.all { it == 0.toByte() } } }

    /** The one connection opened for the URL path [path]. */
    fun connectionTo(path: String): FakeHttpsConnection =
        synchronized(opened) { opened.single { it.url.path == path } }

    /** Call [id] of [request], not started: for a test that runs several calls at once. */
    fun flight(
        request: TestRequest,
        id: Long,
        keep: (PluginAnswer) -> Any? = { it },
    ): InFlight = InFlight(plugin, id, request, keep)
}

/**
 * One call of a test that runs several at once. [run] runs it as the bridge does, on the thread
 * the test picks. Its first answer goes through [keep] into [answer] on the answering thread:
 * the answer itself by default, or what [keep] makes of it, so a test of large replies holds
 * none of their copies. [keep] must not throw: it runs inside the plugin's answer.
 */
internal class InFlight(
    private val plugin: HttpsPlugin,
    id: Long,
    request: TestRequest,
    private val keep: (PluginAnswer) -> Any?,
) {
    /** The call's payload, to check its wipe. */
    val payload: ByteArray = request.encode()

    private val answered = CountDownLatch(1)
    private val done = CountDownLatch(1)

    /** What [keep] made of the call's answer; null while it has none. */
    @Volatile var answer: Any? = null
        private set

    val call: PluginCall = PluginTesting.forTest(plugin, id, HttpsPlugin.SEND, payload) {
        answer = keep(it)
        answered.countDown()
    }

    /** Runs the call on this thread, as the bridge's pool thread does. */
    fun run() {
        try {
            PluginTesting.runOnCall(plugin, call)
        } finally {
            done.countDown()
        }
    }

    /** What the bridge does when Rust cancels the call: abandon, then `onCancel`. */
    fun cancel() {
        PluginTesting.cancelForTest(call)
        plugin.onCancel(call.id)
    }

    /** Whether the call was answered within the hang guard. */
    fun awaitAnswer(): Boolean = answered.await(HANG_GUARD_S, TimeUnit.SECONDS)

    /** Whether [run] returned within the hang guard. */
    fun awaitDone(): Boolean = done.await(HANG_GUARD_S, TimeUnit.SECONDS)
}

/** A stream of [size] bytes of [fill], held in no array: a large body for the fake to play. */
internal class FilledInput(private val size: Int, private val fill: Byte) : InputStream() {
    private var given = 0

    override fun read(): Int {
        if (given == size) return -1
        given++
        return fill.toInt() and 0xff
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (len == 0) return 0
        if (given == size) return -1
        val n = minOf(len, size - given)
        b.fill(fill, off, off + n)
        given += n
        return n
    }
}

/** A reply as the wire lays it out, written with the host's codec: the test's reference. */
internal fun expectedReply(status: Int, kept: List<String?>, body: ByteArray): ByteArray {
    val w = dev.framebind.host.plugin.MessageWriter().u8(1).u32(status.toLong())
    w.listLen(kept.size)
    for (value in kept) if (value == null) w.none() else w.some().str(value)
    w.bytes(body)
    return w.finish()
}

/** The answer of a reply of [status], [kept] values and [body], as [expectedReply] lays it out. */
internal fun replyOf(
    status: Int,
    kept: List<String?> = emptyList(),
    body: ByteArray = ByteArray(0),
): PluginAnswer = PluginAnswer.Reply(expectedReply(status, kept, body))

/** The answer of an error [code] with its fixed message. */
internal fun errorOf(code: HttpsErrorCode) = PluginAnswer.Error(code.code, code.message)
