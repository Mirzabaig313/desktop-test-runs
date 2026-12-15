package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.MalformedURLException
import java.net.URL
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicInteger
import javax.net.ssl.HttpsURLConnection

/**
 * What sends a request that passed every check of [RequestCheck] and the platform-stores check:
 * the seam between [HttpsPlugin]'s refusals and the network. The public constructors use
 * [HttpsConnector]; the refusal tests fill it with a fake that opens nothing.
 */
internal fun interface Connector {
    /**
     * `plugin-bg`, inside [HttpsPlugin.onCall], on up to [HttpsPlugin.concurrency] threads at
     * once, so a connector keeps what one call needs in that call. Sends [request] and sees
     * that [call] is answered once, with a reply in the layout of
     * `plugins/https/wire-vectors.txt` or one [HttpsErrorCode]: from here, or by a watchdog of
     * its own, and not at all once Rust has
     * cancelled the call (the bridge has answered it then). The call's payload is already
     * zero-filled; [request] holds copies. [HttpsPlugin] zero-fills the request's body and
     * header values once this returns, so a connector copies nothing of [request] into a field
     * and is done with it on return.
     */
    fun send(request: HttpsRequest, call: PluginCall)

    /** Main thread, from [HttpsPlugin.onAttach]: the host, for the connect watchdog. */
    fun attach(host: PluginHost) {}

    /** `plugin-control`, from [HttpsPlugin.onCancel]: ends call [callId]'s connection, if any. */
    fun cancel(callId: Long) {}

    /** Main thread, from [HttpsPlugin.onDetach]: ends every connection still open. */
    fun detach() {}
}

/**
 * The connector over the platform's `HttpsURLConnection`, with the platform's trust: it sets no
 * socket factory, hostname check or trust store of its own. Each call opens a connection with no
 * redirects and no cache, the request's connect bound and, as `readTimeout`, its deadline as the
 * bound of each read. Rust's call timeout is the whole-request deadline: its cancel reaches
 * [cancel], which disconnects. A watchdog on [PluginHost.schedule] bounds `connect()`, which
 * holds DNS (no bound of its own), the TCP connect, the TLS handshake and the request headers:
 * when it fires first it disconnects and answers code 2 itself, since `disconnect()` cannot cut
 * a DNS lookup short. Every method but `GET` streams its body, of 0 bytes when it has none, at a
 * fixed length, so the platform never buffers it to send it again after a failure.
 *
 * The reply is built in one array ([ReplyBuffer]) and handed to `PluginCall.reply`, which
 * zero-fills it once Rust copied it; every other array is zero-filled here on every path. A
 * reply handed on keeps the connection for reuse (its stream read to the end and closed); every
 * other end disconnects it.
 *
 * Holds no request: the one field per call is the open connection, in [connections] for
 * [cancel] and [detach] only, removed on every path. [open] and [allocate] are the tests' seams.
 *
 * Several calls run at once, so what calls share is safe across threads: [host] is volatile and
 * written once at attach, [connections] is a concurrent map keyed by call id (each call puts,
 * and removes only, its own entry), and [open] and [allocate] keep no state. A call's watchdog,
 * the state it races with `connect()`, its reply buffer and its streams are locals of that call:
 * one call's watchdog, cancel or wipe reaches no other call.
 */
internal class HttpsConnector(
    private val open: (URL) -> HttpsURLConnection = ::openHttps,
    private val allocate: (Int) -> ByteArray = ::ByteArray,
) : Connector {
    @Volatile private var host: PluginHost? = null

    /**
     * The connection of each running call, by call id: at most the plugin's
     * [HttpsPlugin.concurrency] entries, one per running call, each removed when its call ends.
     */
    private val connections = ConcurrentHashMap<Long, HttpsURLConnection>()

    override fun attach(host: PluginHost) {
        this.host = host
    }

    override fun cancel(callId: Long) {
        connections[callId]?.disconnect()
    }

    /**
     * Disconnects every connection even when one `disconnect()` throws; after the loop it
     * rethrows the first `VirtualMachineError`, else the first other throw, with the later
     * throws added as suppressed.
     */
    override fun detach() {
        var fatal: VirtualMachineError? = null
        var failure: Throwable? = null
        for (connection in connections.values) {
            try {
                connection.disconnect()
            } catch (e: Throwable) {
                if (e is VirtualMachineError && fatal == null) fatal = e
                // One instance thrown twice cannot suppress itself.
                if (failure == null) failure = e else if (e !== failure) failure.addSuppressed(e)
            }
        }
        val first = failure ?: return
        throw fatal ?: first
    }

    override fun send(request: HttpsRequest, call: PluginCall) {
        // No host means no watchdog: never connect unbounded.
        val host = host ?: return fail(HttpsErrorCode.IO, call)
        val url = checkedUrl(request) ?: return fail(HttpsErrorCode.REFUSED, call)
        val connection = try {
            open(url)
        } catch (e: IOException) {
            return fail(errorCodeOf(e), call)
        }
        connections[call.id] = connection
        var reusable = false
        try {
            // Registered first: a cancel that came before has run its onCancel already.
            if (call.isCancelled) return
            reusable = exchange(connection, request, call, host)
        } finally {
            connections.remove(call.id, connection)
            if (!reusable) connection.disconnect()
        }
    }

    /** Sends [request] on [c] and answers [call]; true when a reply was handed on. */
    private fun exchange(
        c: HttpsURLConnection,
        request: HttpsRequest,
        call: PluginCall,
        host: PluginHost,
    ): Boolean {
        try {
            configure(c, request)
            // Both stores are captured when a connection is opened, so check again after it.
            if (platformStores()) {
                fail(HttpsErrorCode.PLATFORM_STORES, call)
                return false
            }
            if (!connectWatched(c, request, call, host)) return false
            if (request.method != HttpsMethod.GET) {
                sendBody(c, request.body)
                if (call.isCancelled) return false
            }
            return respond(c, request, call)
        } catch (e: IOException) {
            fail(errorCodeOf(e), call)
            return false
        }
    }

    /**
     * Writes [body] from its own array, so no copy is made, and zero-fills it once handed to the
     * connection, written or not, before the response is read.
     */
    private fun sendBody(c: HttpsURLConnection, body: ByteArray?) {
        try {
            c.outputStream.use { out -> body?.let { out.write(it) } }
        } finally {
            body?.fill(0)
        }
    }

    private fun configure(c: HttpsURLConnection, request: HttpsRequest) {
        c.instanceFollowRedirects = false
        c.useCaches = false
        c.connectTimeout = request.connectTimeoutMs.toInt()
        c.readTimeout = request.deadlineMs.toInt()
        c.requestMethod = request.method.name
        for (header in request.headers) {
            // Checked printable ASCII; the String cannot be wiped (a recorded limit).
            c.setRequestProperty(header.name, String(header.value, Charsets.US_ASCII))
        }
        // A GET with doOutput becomes a POST on the platform, so a GET never sets it.
        if (request.method != HttpsMethod.GET) {
            c.doOutput = true
            c.setFixedLengthStreamingMode(request.body?.size ?: 0)
        }
    }

    /**
     * Arms the watchdog, connects and settles the race with it: true when [c] is connected and
     * the call goes on. False when the call is answered or cancelled: the watchdog fired (it
     * answered code 2, even when `connect()` then returned), `connect()` failed, the host
     * refused the watchdog (code 4, nothing connected), or Rust cancelled the call.
     */
    private fun connectWatched(
        c: HttpsURLConnection,
        request: HttpsRequest,
        call: PluginCall,
        host: PluginHost,
    ): Boolean {
        val state = AtomicInteger(CONNECTING)
        val watchdog = try {
            host.schedule(request.connectTimeoutMs) {
                if (state.compareAndSet(CONNECTING, FIRED)) {
                    try {
                        c.disconnect()
                    } finally {
                        fail(HttpsErrorCode.TIMEOUT, call)
                    }
                }
            }
        } catch (e: RejectedExecutionException) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        // A host shutting down hands back a cancelled future: such a block never runs.
        if (watchdog.isCancelled) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        // A cancel during the settings found no engine to stop (a disconnect before connect
        // does nothing), so connect() would run DNS, TCP, TLS and send the request headers.
        if (call.isCancelled) {
            state.compareAndSet(CONNECTING, CONNECTED)
            watchdog.cancel(false)
            return false
        }
        var failure: IOException? = null
        var settled = false
        try {
            c.connect()
        } catch (e: IOException) {
            failure = e
        } finally {
            // One of the two wins: a block that starts after this does nothing.
            settled = state.compareAndSet(CONNECTING, CONNECTED)
            watchdog.cancel(false)
        }
        if (!settled) return false
        failure?.let {
            fail(errorCodeOf(it), call)
            return false
        }
        return !call.isCancelled
    }

    /** Reads the status, the kept headers and the body; true when a reply was handed on. */
    private fun respond(c: HttpsURLConnection, request: HttpsRequest, call: PluginCall): Boolean {
        val status = c.responseCode
        // Rust refuses a reply outside the wire's range, so it is never sent.
        if (status !in MIN_STATUS..MAX_STATUS) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        val values = request.kept.map { c.getHeaderField(it) }
        if (!values.all { it == null || ReplyBuffer.isKeptValue(it) }) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        // From 400 up the platform puts the body on the error stream, null when there is none.
        val stream = if (status >= FIRST_ERROR_STATUS) c.errorStream else c.inputStream
        val length = c.contentLengthLong
        val sent = try {
            readReply(stream, ReplyBuffer(status, values, length, cap(request), allocate), call)
        } catch (e: Throwable) {
            try {
                stream?.close()
            } catch (closing: Throwable) {
                e.addSuppressed(closing)
            }
            throw e
        }
        // The call is answered or cancelled by now: a failed close answers nothing again, and
        // the connection is not reused (false disconnects it).
        return try {
            stream?.close()
            sent
        } catch (e: IOException) {
            false
        }
    }

    /** Reads [stream] into [buffer] and hands the reply on; any other end wipes [buffer]. */
    private fun readReply(stream: InputStream?, buffer: ReplyBuffer, call: PluginCall): Boolean {
        var handed = false
        try {
            if (stream != null && !buffer.readBody(stream)) {
                fail(HttpsErrorCode.TOO_LARGE, call)
                return false
            }
            if (call.isCancelled) return false
            val reply = buffer.take()
            handed = true
            // PluginCall zero-fills the array once Rust copied it, an ignored answer's too.
            call.reply(reply)
            return true
        } finally {
            if (!handed) buffer.wipe()
        }
    }

    private companion object {
        /**
         * Answers [call] with [code] unless Rust has cancelled it: the bridge has answered a
         * cancelled call, and the failure is then only the end of its connection.
         */
        fun fail(code: HttpsErrorCode, call: PluginCall) {
            if (!call.isCancelled) code.answer(call)
        }

        /** The watchdog's states: armed, connect returned first, the watchdog fired first. */
        const val CONNECTING = 0
        const val CONNECTED = 1
        const val FIRED = 2

        /** The status range of the wire: HTTP's status codes (RFC 9110, section 15). */
        const val MIN_STATUS = 100
        const val MAX_STATUS = 599

        /** The first status whose body the platform gives as the error stream. */
        const val FIRST_ERROR_STATUS = 400

        /** The request's body cap, at most [HttpsPlugin.MAX_BODY_BYTES] by [RequestCheck]. */
        fun cap(request: HttpsRequest): Int = request.maxBodyBytes.toInt()
    }
}

/**
 * The URL of [request], built from [RequestCheck.url], or null when the platform's parse of it
 * does not give back the request's host, port and path exactly.
 */
internal fun checkedUrl(request: HttpsRequest): URL? {
    val url = try {
        URL(RequestCheck.url(request))
    } catch (e: MalformedURLException) {
        return null
    }
    return if (urlMatches(url, request)) url else null
}

/**
 * Whether [url] is `https` to [request]'s host and port (443 when the URL names none) with its
 * path and query, no user info and no fragment.
 */
internal fun urlMatches(url: URL, request: HttpsRequest): Boolean {
    val port = if (url.port == -1) url.defaultPort else url.port
    return url.protocol == "https" && url.host == request.host &&
        port.toLong() == request.port && url.userInfo == null && url.ref == null &&
        url.file == request.path
}

/** Opens [url] on the platform's stack; a connection that is not HTTPS is closed and refused. */
private fun openHttps(url: URL): HttpsURLConnection {
    val connection = url.openConnection()
    if (connection is HttpsURLConnection) return connection
    (connection as? HttpURLConnection)?.disconnect()
    throw IOException()
}

/**
 * The platform half's error codes, the same for every half of the plugin (the wire's error table,
 * which the Rust half maps to `HttpsError`), each with one fixed English message: a message
 * never carries an exception's text, which may hold a URL.
 */
internal enum class HttpsErrorCode(val code: Int, val message: String) {
    /**
     * DNS failed, the host refused the connection, or no route led to it. Any other failure of
     * `connect()` that is not a timeout or a TLS failure, a reset included, is [IO]: `connect()`
     * can already have sent the request headers.
     */
    CONNECT(1, "connect failed"),

    /** The connect watchdog fired, or a read's bound ran out. */
    TIMEOUT(2, "timed out"),

    /** The TLS handshake failed, an untrusted certificate included. */
    TLS(3, "TLS failed"),

    /**
     * The connection failed or was reset, during `connect()` or after it, a kept header value is
     * over its cap or holds a byte outside printable ASCII and tab, the status is outside 100
     * to 599, or another failure.
     */
    IO(4, "I/O failed"),

    /** The response body is over the request's cap. */
    TOO_LARGE(5, "response too large"),

    /** The request was refused before any I/O by this half's checks. */
    REFUSED(6, "request refused"),

    /** A process-wide cookie handler or response cache is set, so the call was refused. */
    PLATFORM_STORES(7, "the platform stores cookies or responses"),
    ;

    /** Answers [call] with this code and its message. */
    fun answer(call: PluginCall) = call.error(code, message)
}
