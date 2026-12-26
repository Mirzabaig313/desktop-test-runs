package dev.framebind.plugin.https

/**
 * The checks of a read request against this half's own allowed hosts and caps, the twin of the
 * Rust half's `request.rs` (`check`): every one the Rust half makes before it encodes a request,
 * made again here because the request crosses the channel. Each failure is a [RequestRefusal],
 * which the plugin answers [HttpsErrorCode.REFUSED] before any connection.
 */
internal object RequestCheck {
    /** The only scheme a URL has. */
    private const val SCHEME = "https://"

    /**
     * The request headers only the platform's HTTP stack may write, in lower case. It makes the
     * first four from the URL and the body, and a request that sets one could say something else
     * than what is sent. `Expect` is refused on every platform alike: after a server's 417 to it,
     * the Linux half's libcurl sends the request again, its body included, and no app needs it.
     * Rust twin `FRAMING_HEADERS`.
     */
    private val FRAMING_HEADERS =
        listOf("host", "content-length", "transfer-encoding", "connection", "expect")

    /** The header a request with a body carries. */
    private const val CONTENT_TYPE = "content-type"

    /** The longest kept response header name, in bytes; Rust twin `MAX_KEPT_NAME_BYTES`. */
    const val MAX_KEPT_NAME_BYTES = 64

    /** The dot segments in lower case: `.` and `..`, each dot also as `%2e`. */
    private val DOT_SEGMENTS = listOf(".", "%2e", "..", ".%2e", "%2e.", "%2e%2e")

    /** The characters of an HTTP token besides ASCII letters and digits (RFC 9110, `tchar`). */
    private const val TOKEN_MARKS = "!#$%&'*+-.^_`|~"

    /** Checks [request] against [allowed] and the caps; throws [RequestRefusal] on a failure. */
    fun check(request: HttpsRequest, allowed: AllowedHosts) {
        refuseUnless(isAllowed(request, allowed))
        refuseUnless(isPath(request.path) && url(request).length <= HttpsPlugin.MAX_URL_BYTES)
        refuseUnless(areHeaders(request.headers))
        refuseUnless(areKeptNames(request.kept))
        refuseUnless(areLimits(request))
        refuseUnless(isBody(request))
    }

    /**
     * The URL this half sends: the scheme, the host, `:port` unless the port is 443, the path
     * and query. It can be shorter than the URL the app gave, which may name `:443`, so a request
     * the Rust half passed at its length cap passes here too.
     */
    fun url(request: HttpsRequest): String =
        if (request.port == HostGrammar.HTTPS_PORT.toLong()) {
            SCHEME + request.host + request.path
        } else {
            SCHEME + request.host + ":" + request.port + request.path
        }

    private fun refuseUnless(passes: Boolean) {
        if (!passes) throw RequestRefusal()
    }

    /**
     * The host, lower-cased as it was read, and the port equal one allowed pair exactly. Every
     * allowed pair passed [HostGrammar.parseEntry], so a host that matches one is a DNS name and
     * not an IP literal, and a port that matches one is 1 to 65535.
     */
    private fun isAllowed(request: HttpsRequest, allowed: AllowedHosts): Boolean =
        allowed.allows(request.host, request.port)

    /**
     * A path and query that starts with one `/` (not `//`, which a client may read as a new
     * host), holds only printable ASCII other than space, `\` (which some parsers read as
     * `/`) and `#` (a fragment, which the Rust half refuses anywhere in the URL), and has no
     * dot segment ([isDotSegment]) before its query.
     */
    private fun isPath(path: String): Boolean =
        path.startsWith('/') && !path.startsWith("//") &&
            path.all { it in '!'..'~' && it != '\\' && it != '#' } &&
            path.substringBefore('?').split('/').none(::isDotSegment)

    /**
     * A segment that is `.` or `..`, written plainly or with `%2e` for a dot in either case: a
     * URL parser can resolve such a segment, so the path sent would differ from the path
     * checked. The Rust twin is `is_dot_segment` in `request.rs`.
     */
    private fun isDotSegment(segment: String): Boolean =
        DOT_SEGMENTS.any { it.equals(segment, ignoreCase = true) }

    /**
     * At most [HttpsPlugin.MAX_HEADER_BYTES] bytes of names and values together; each name a
     * token and not a framing header, each value printable ASCII and tab, no name twice (ASCII
     * case-insensitive). [RequestReader] has refused more than [HttpsPlugin.MAX_HEADERS].
     */
    private fun areHeaders(headers: List<RequestHeader>): Boolean {
        if (!headers.all { isToken(it.name) && isHeaderValue(it.value) }) return false
        // Tokens are ASCII, so a name's length is its byte count.
        val bytes = headers.sumOf { it.name.length.toLong() + it.value.size }
        if (bytes > HttpsPlugin.MAX_HEADER_BYTES) return false
        val names = headers.map { HostGrammar.lowerAscii(it.name) }
        return names.none { it in FRAMING_HEADERS } && names.toSet().size == names.size
    }

    /**
     * Each name a token of at most [MAX_KEPT_NAME_BYTES], no name twice (ASCII
     * case-insensitive). [RequestReader] has refused more than [HttpsPlugin.MAX_KEPT_HEADERS].
     */
    private fun areKeptNames(kept: List<String>): Boolean {
        if (!kept.all { isToken(it) && it.length <= MAX_KEPT_NAME_BYTES }) return false
        val names = kept.map(HostGrammar::lowerAscii)
        return names.toSet().size == names.size
    }

    /**
     * The connect bound, the deadline and the body cap each 1 to its cap: this half's cap for
     * the connect bound, the `readTimeout` and the reply buffer, whatever the request asks.
     */
    private fun areLimits(request: HttpsRequest): Boolean =
        request.connectTimeoutMs in 1L..HttpsPlugin.MAX_CONNECT_TIMEOUT_MS &&
            request.deadlineMs in 1L..HttpsPlugin.MAX_DEADLINE_MS &&
            request.maxBodyBytes in 1L..HttpsPlugin.MAX_BODY_BYTES

    /**
     * No body on a `GET`, since the platform turns a `GET` with a body into a `POST`; a body of
     * at most the request's cap; and a `Content-Type` header with any body, an empty one
     * included, since the platform adds a form type to a body that names none.
     */
    private fun isBody(request: HttpsRequest): Boolean {
        val body = request.body ?: return true
        return request.method != HttpsMethod.GET &&
            body.size <= request.maxBodyBytes &&
            request.headers.any { HostGrammar.lowerAscii(it.name) == CONTENT_TYPE }
    }

    /** An HTTP token (RFC 9110 section 5.6.2): one or more `tchar`s, ASCII only. */
    private fun isToken(name: String): Boolean =
        name.isNotEmpty() &&
            name.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in TOKEN_MARKS }

    /** Printable ASCII (0x20 to 0x7E) and tab only, so no CR or LF ends the header early. */
    private fun isHeaderValue(value: ByteArray): Boolean =
        value.all { it == '\t'.code.toByte() || it in 0x20..0x7e }
}
