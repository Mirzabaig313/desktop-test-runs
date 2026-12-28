package dev.framebind.plugin.https

/**
 * Checks a request against this half's own hosts and caps. Every check of the Rust half is made
 * again, since the request crosses the channel.
 */
internal object RequestCheck {
    private const val SCHEME = "https://"

    /**
     * Headers only the platform may write: one set by the app could contradict what is sent.
     * `Expect` is refused too: after a 417, libcurl (Linux half) would send the body again.
     */
    private val FRAMING_HEADERS =
        listOf("host", "content-length", "transfer-encoding", "connection", "expect")

    private const val CONTENT_TYPE = "content-type"

    const val MAX_KEPT_NAME_BYTES = 64

    /** `.` and `..`, each dot also as `%2e`. */
    private val DOT_SEGMENTS = listOf(".", "%2e", "..", ".%2e", "%2e.", "%2e%2e")

    /** `tchar` (RFC 9110) besides letters and digits. */
    private const val TOKEN_MARKS = "!#$%&'*+-.^_`|~"

    fun check(request: HttpsRequest, allowed: AllowedHosts) {
        refuseUnless(isAllowed(request, allowed))
        refuseUnless(isPath(request.path) && url(request).length <= HttpsPlugin.MAX_URL_BYTES)
        refuseUnless(areHeaders(request.headers))
        refuseUnless(areKeptNames(request.kept))
        refuseUnless(areLimits(request))
        refuseUnless(isBody(request))
    }

    /** Leaves out port 443, so it is never longer than the app's URL, which may name it. */
    fun url(request: HttpsRequest): String =
        if (request.port == HostGrammar.HTTPS_PORT.toLong()) {
            SCHEME + request.host + request.path
        } else {
            SCHEME + request.host + ":" + request.port + request.path
        }

    private fun refuseUnless(passes: Boolean) {
        if (!passes) throw RequestRefusal()
    }

    /** An allowed pair is always a DNS name with a valid port, so an exact match is enough. */
    private fun isAllowed(request: HttpsRequest, allowed: AllowedHosts): Boolean =
        allowed.allows(request.host, request.port)

    /**
     * One leading `/` (`//` may read as a host), printable ASCII without space, `\` (some parsers
     * read it as `/`) or `#`, and no dot segment before the query.
     */
    private fun isPath(path: String): Boolean =
        path.startsWith('/') && !path.startsWith("//") &&
            path.all { it in '!'..'~' && it != '\\' && it != '#' } &&
            path.substringBefore('?').split('/').none(::isDotSegment)

    /**
     * A URL parser may resolve dot segments, so the path sent would differ from the path checked.
     */
    private fun isDotSegment(segment: String): Boolean =
        DOT_SEGMENTS.any { it.equals(segment, ignoreCase = true) }

    /**
     * Token names that are not framing headers, printable values, no name twice. The reader has
     * checked the count.
     */
    private fun areHeaders(headers: List<RequestHeader>): Boolean {
        if (!headers.all { isToken(it.name) && isHeaderValue(it.value) }) return false
        // Tokens are ASCII, so length is byte count.
        val bytes = headers.sumOf { it.name.length.toLong() + it.value.size }
        if (bytes > HttpsPlugin.MAX_HEADER_BYTES) return false
        val names = headers.map { HostGrammar.lowerAscii(it.name) }
        return names.none { it in FRAMING_HEADERS } && names.toSet().size == names.size
    }

    private fun areKeptNames(kept: List<String>): Boolean {
        if (!kept.all { isToken(it) && it.length <= MAX_KEPT_NAME_BYTES }) return false
        val names = kept.map(HostGrammar::lowerAscii)
        return names.toSet().size == names.size
    }

    /** These caps bound the watchdog, the read timeout and the reply buffer. */
    private fun areLimits(request: HttpsRequest): Boolean =
        request.connectTimeoutMs in 1L..HttpsPlugin.MAX_CONNECT_TIMEOUT_MS &&
            request.deadlineMs in 1L..HttpsPlugin.MAX_DEADLINE_MS &&
            request.maxBodyBytes in 1L..HttpsPlugin.MAX_BODY_BYTES

    /**
     * No body on a GET, which the platform would turn into a POST. Any body needs a `Content-Type`,
     * or the platform adds a form type.
     */
    private fun isBody(request: HttpsRequest): Boolean {
        val body = request.body ?: return true
        return request.method != HttpsMethod.GET &&
            body.size <= request.maxBodyBytes &&
            request.headers.any { HostGrammar.lowerAscii(it.name) == CONTENT_TYPE }
    }

    private fun isToken(name: String): Boolean =
        name.isNotEmpty() &&
            name.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in TOKEN_MARKS }

    /** No CR or LF, which would end the header early. */
    private fun isHeaderValue(value: ByteArray): Boolean =
        value.all { it == '\t'.code.toByte() || it in 0x20..0x7e }
}
