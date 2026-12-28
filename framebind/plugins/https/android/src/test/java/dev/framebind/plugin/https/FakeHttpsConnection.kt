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

internal class Script(
    var status: Int = 200,
    var headers: Map<String, String> = emptyMap(),
    var body: ByteArray = ByteArray(0),
    var source: (() -> InputStream)? = null,
    var contentLength: Long = -1,
    var hasErrorStream: Boolean = true,
    var gzip: Boolean = false,
    var chunk: Int = Int.MAX_VALUE,
    var connectError: IOException? = null,
    var readError: Pair<Int, IOException>? = null,
    var writeError: IOException? = null,
    var responseError: IOException? = null,
    var closeError: IOException? = null,
    var connectsAfterDisconnect: Boolean = false,
    var onOpen: () -> Unit = {},
    var onConfigure: () -> Unit = {},
    var onConnect: () -> Unit = {},
    var onWrite: () -> Unit = {},
    var onRead: () -> Unit = {},
    var onEnd: () -> Unit = {},
    var onDisconnect: () -> Unit = {},
)

/**
 * Opens nothing. Like the platform it refuses settings after `connect()`, and like okhttp a
 * `disconnect()` before `connect()` does nothing.
 */
internal class FakeHttpsConnection(url: URL, val script: Script) :
    HttpsURLConnection(url) {
    val properties = ArrayList<Pair<String, String>>()
    var methodSet: String? = null
    var doOutputCalls = 0
    var fixedLength: Long? = null
    var connects = 0

    /** Disconnects come from other threads. */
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

    // The JDK refuses PATCH, which Android accepts.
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

/** A hang guard only. */
internal const val HANG_GUARD_S = 10L

internal class Harness(
    val script: Script = Script(),
    hosts: Set<String> = VECTOR_HOSTS,
    scheduleLimit: Int = 1_024,
    attach: Boolean = true,
    private val scriptOf: (URL) -> Script = { script },
    concurrency: Int = HttpsPlugin.DEFAULT_CONCURRENCY,
) {
    val host = TestPluginHost(scheduleLimit = scheduleLimit)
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

    var call: PluginCall? = null
        private set

    var payload: ByteArray = ByteArray(0)
        private set

    val connection: FakeHttpsConnection get() = opened.single()

    fun run(request: TestRequest, id: Long = 1): PluginAnswer? {
        var answer: PluginAnswer? = null
        payload = request.encode()
        val made = PluginTesting.forTest(plugin, id, HttpsPlugin.SEND, payload) { answer = it }
        call = made
        PluginTesting.runOnCall(plugin, made)
        return answer
    }

    fun cancel() {
        val running = call ?: error("no call")
        PluginTesting.cancelForTest(running)
        plugin.onCancel(running.id)
    }

    fun everyBufferIsZero(): Boolean =
        synchronized(allocated) { allocated.all { a -> a.all { it == 0.toByte() } } }

    fun connectionTo(path: String): FakeHttpsConnection =
        synchronized(opened) { opened.single { it.url.path == path } }

    fun flight(
        request: TestRequest,
        id: Long,
        keep: (PluginAnswer) -> Any? = { it },
    ): InFlight = InFlight(plugin, id, request, keep)
}

/**
 * [keep] turns the answer into what is stored, so large replies are not copied. It must not throw,
 * as it runs inside the plugin's answer.
 */
internal class InFlight(
    private val plugin: HttpsPlugin,
    id: Long,
    request: TestRequest,
    private val keep: (PluginAnswer) -> Any?,
) {
    val payload: ByteArray = request.encode()

    private val answered = CountDownLatch(1)
    private val done = CountDownLatch(1)

    @Volatile var answer: Any? = null
        private set

    val call: PluginCall = PluginTesting.forTest(plugin, id, HttpsPlugin.SEND, payload) {
        answer = keep(it)
        answered.countDown()
    }

    fun run() {
        try {
            PluginTesting.runOnCall(plugin, call)
        } finally {
            done.countDown()
        }
    }

    fun cancel() {
        PluginTesting.cancelForTest(call)
        plugin.onCancel(call.id)
    }

    fun awaitAnswer(): Boolean = answered.await(HANG_GUARD_S, TimeUnit.SECONDS)

    fun awaitDone(): Boolean = done.await(HANG_GUARD_S, TimeUnit.SECONDS)
}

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

internal fun expectedReply(status: Int, kept: List<String?>, body: ByteArray): ByteArray {
    val w = dev.framebind.host.plugin.MessageWriter().u8(1).u32(status.toLong())
    w.listLen(kept.size)
    for (value in kept) if (value == null) w.none() else w.some().str(value)
    w.bytes(body)
    return w.finish()
}

internal fun replyOf(
    status: Int,
    kept: List<String?> = emptyList(),
    body: ByteArray = ByteArray(0),
): PluginAnswer = PluginAnswer.Reply(expectedReply(status, kept, body))

internal fun errorOf(code: HttpsErrorCode) = PluginAnswer.Error(code.code, code.message)
