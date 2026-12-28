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

/** Sends a request that passed every check. A fake in the refusal tests. */
internal fun interface Connector {
    /**
     * Called on up to [HttpsPlugin.concurrency] threads at once. Answers [call] once, unless Rust
     * has cancelled it. [HttpsPlugin] zero-fills the body and header values after this returns, so
     * keep no part of [request].
     */
    fun send(request: HttpsRequest, call: PluginCall)

    /** Main thread. */
    fun attach(host: PluginHost) {}

    /** `plugin-control`. Ends the call's connection, if any. */
    fun cancel(callId: Long) {}

    /** Main thread. Ends every open connection. */
    fun detach() {}
}

/**
 * Sends over `HttpsURLConnection` with the platform's trust: no socket factory, hostname check or
 * trust store of its own. No redirects, no cache.
 *
 * A watchdog bounds `connect()`, which covers DNS, TCP, TLS and sending the headers. It answers the
 * call itself, since `disconnect()` cannot cut a DNS lookup short. The read timeout bounds each
 * read; the whole request's deadline is Rust's cancel.
 *
 * The reply is handed to `PluginCall.reply`, which zero-fills it once Rust has copied it; every
 * other array is zero-filled here on every path. Calls run at once and share only [host] and
 * [connections].
 */
internal class HttpsConnector(
    private val open: (URL) -> HttpsURLConnection = ::openHttps,
    private val allocate: (Int) -> ByteArray = ::ByteArray,
) : Connector {
    @Volatile private var host: PluginHost? = null

    /** For [cancel] and [detach] only. */
    private val connections = ConcurrentHashMap<Long, HttpsURLConnection>()

    override fun attach(host: PluginHost) {
        this.host = host
    }

    override fun cancel(callId: Long) {
        connections[callId]?.disconnect()
    }

    /**
     * Disconnects all, even if one `disconnect()` throws, then rethrows the first
     * `VirtualMachineError`, else the first failure, with the others suppressed.
     */
    override fun detach() {
        var fatal: VirtualMachineError? = null
        var failure: Throwable? = null
        for (connection in connections.values) {
            try {
                connection.disconnect()
            } catch (e: Throwable) {
                if (e is VirtualMachineError && fatal == null) fatal = e
                if (failure == null) failure = e else if (e !== failure) failure.addSuppressed(e)
            }
        }
        val first = failure ?: return
        throw fatal ?: first
    }

    override fun send(request: HttpsRequest, call: PluginCall) {
        // No host, no watchdog: never connect unbounded.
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
            // A cancel before this point has run its `onCancel` already.
            if (call.isCancelled) return
            reusable = exchange(connection, request, call, host)
        } finally {
            connections.remove(call.id, connection)
            if (!reusable) connection.disconnect()
        }
    }

    private fun exchange(
        c: HttpsURLConnection,
        request: HttpsRequest,
        call: PluginCall,
        host: PluginHost,
    ): Boolean {
        try {
            configure(c, request)
            // A connection captures both stores when it is opened, so check again.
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
     * Writes [body] without a copy and zero-fills it, written or not, before the response is read.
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
            // A `String` cannot be wiped.
            c.setRequestProperty(header.name, String(header.value, Charsets.US_ASCII))
        }
        // The platform turns a GET with `doOutput` into a POST.
        if (request.method != HttpsMethod.GET) {
            c.doOutput = true
            c.setFixedLengthStreamingMode(request.body?.size ?: 0)
        }
    }

    /** Connects under the watchdog. False if the call has been answered or cancelled. */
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
        // A host that is shutting down returns a cancelled future, and the block never runs.
        if (watchdog.isCancelled) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        // `disconnect()` before `connect()` does nothing, so without this a cancelled request would
        // still be sent.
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
            // Only one side wins the exchange.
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

    private fun respond(c: HttpsURLConnection, request: HttpsRequest, call: PluginCall): Boolean {
        val status = c.responseCode
        // Rust refuses a reply with such a status.
        if (status !in MIN_STATUS..MAX_STATUS) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        val values = request.kept.map { c.getHeaderField(it) }
        if (!values.all { it == null || ReplyBuffer.isKeptValue(it) }) {
            fail(HttpsErrorCode.IO, call)
            return false
        }
        // From 400 up the body is on the error stream, which is null if there is none.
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
        // The call is already answered or cancelled, so a failed close only stops reuse.
        return try {
            stream?.close()
            sent
        } catch (e: IOException) {
            false
        }
    }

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
            // PluginCall zero-fills the array once Rust has copied it, also when it ignores the
            // answer.
            call.reply(reply)
            return true
        } finally {
            if (!handed) buffer.wipe()
        }
    }

    private companion object {
        /** A cancelled call is already answered by the bridge. */
        fun fail(code: HttpsErrorCode, call: PluginCall) {
            if (!call.isCancelled) code.answer(call)
        }

        const val CONNECTING = 0
        const val CONNECTED = 1
        const val FIRED = 2

        const val MIN_STATUS = 100
        const val MAX_STATUS = 599

        const val FIRST_ERROR_STATUS = 400

        fun cap(request: HttpsRequest): Int = request.maxBodyBytes.toInt()
    }
}

/** Null if the platform does not parse back exactly the request's host, port and path. */
internal fun checkedUrl(request: HttpsRequest): URL? {
    val url = try {
        URL(RequestCheck.url(request))
    } catch (e: MalformedURLException) {
        return null
    }
    return if (urlMatches(url, request)) url else null
}

internal fun urlMatches(url: URL, request: HttpsRequest): Boolean {
    val port = if (url.port == -1) url.defaultPort else url.port
    return url.protocol == "https" && url.host == request.host &&
        port.toLong() == request.port && url.userInfo == null && url.ref == null &&
        url.file == request.path
}

private fun openHttps(url: URL): HttpsURLConnection {
    val connection = url.openConnection()
    if (connection is HttpsURLConnection) return connection
    (connection as? HttpURLConnection)?.disconnect()
    throw IOException()
}

/**
 * Error codes shared with the other platform halves. The messages are fixed, since an exception's
 * text may hold a URL.
 */
internal enum class HttpsErrorCode(val code: Int, val message: String) {
    /**
     * DNS failed, the connection was refused or there was no route. Other failures of `connect()`,
     * a reset included, are [IO], as the headers may have been sent.
     */
    CONNECT(1, "connect failed"),

    TIMEOUT(2, "timed out"),

    TLS(3, "TLS failed"),

    /**
     * Also a kept header value that is too long or not printable ASCII, and a status outside 100 to
     * 599.
     */
    IO(4, "I/O failed"),

    TOO_LARGE(5, "response too large"),

    /** Refused by this half's checks, before any I/O. */
    REFUSED(6, "request refused"),

    /** A process-wide cookie handler or response cache is set. */
    PLATFORM_STORES(7, "the platform stores cookies or responses"),
    ;

    fun answer(call: PluginCall) = call.error(code, message)
}
