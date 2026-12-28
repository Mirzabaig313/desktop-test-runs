package dev.framebind.plugin.https

/** The hosts and ports a request may go to. Same grammar as the Rust half. */
internal class AllowedHosts private constructor(private val pairs: List<HostPort>) {
    private data class HostPort(val host: String, val port: Int)

    /**
     * Exact match; [host] is already lower case. [port] stays a `Long` (a `u32` on the wire), so
     * nothing is narrowed before the comparison.
     */
    fun allows(host: String, port: Long): Boolean =
        pairs.any { it.host == host && it.port.toLong() == port }

    override fun toString(): String = "AllowedHosts(${pairs.size})"

    companion object {
        const val REFUSED_MESSAGE =
            "allowedHosts must hold 1 to ${HttpsPlugin.MAX_ALLOWED_HOSTS} entries, each a " +
                "lower-case host or host:port, " +
                "no two the same"

        /**
         * Null if the list is empty or too long, an entry is not `host` or `host:port`, or two
         * entries name one pair (`host` and `host:443`).
         */
        fun parse(entries: Collection<String>): AllowedHosts? {
            if (entries.isEmpty() || entries.size > HttpsPlugin.MAX_ALLOWED_HOSTS) return null
            val pairs = ArrayList<HostPort>(entries.size)
            for (entry in entries) {
                val (host, port) = HostGrammar.parseEntry(entry) ?: return null
                val pair = HostPort(host, port)
                if (pair in pairs) return null
                pairs += pair
            }
            return AllowedHosts(pairs)
        }

        /** [parse], but throws with [REFUSED_MESSAGE], which names no entry. */
        fun of(entries: Collection<String>): AllowedHosts =
            parse(entries) ?: throw IllegalArgumentException(REFUSED_MESSAGE)

        /**
         * The manifest value, split at each `,` without trimming, so a space beside a comma is
         * refused.
         */
        fun fromMetaData(value: String?): AllowedHosts? = value?.let { parse(it.split(',')) }
    }
}

/**
 * The host and port grammar. Every character class is ASCII, not Unicode, so both halves accept the
 * same strings.
 */
internal object HostGrammar {
    const val HTTPS_PORT = 443

    /** Bytes (RFC 1035). */
    const val MAX_HOST_BYTES = 253

    /** Bytes (RFC 1035). */
    const val MAX_LABEL_BYTES = 63

    private const val MAX_PORT_DIGITS = 5

    private const val MAX_PORT = 65_535

    fun parseEntry(entry: String): Pair<String, Int>? {
        val colon = entry.indexOf(':')
        val host = if (colon < 0) entry else entry.substring(0, colon)
        val port = if (colon < 0) HTTPS_PORT else parsePort(entry.substring(colon + 1))
        return if (port != null && isHost(host)) host to port else null
    }

    /** A lower-case DNS name whose last label is not a number. */
    fun isHost(host: String): Boolean {
        if (host.isEmpty() || host.length > MAX_HOST_BYTES) return false
        return host.split('.').all(::isLabel) && !endsInNumber(host)
    }

    /**
     * Digits only, no leading zero. The platform's parsers also take `+` and other scripts' digits.
     */
    fun parsePort(text: String): Int? {
        if (text.isEmpty() || text.length > MAX_PORT_DIGITS || text[0] == '0') return null
        var value = 0
        for (c in text) {
            if (c !in '0'..'9') return null
            value = value * 10 + (c - '0')
        }
        return if (value <= MAX_PORT) value else null
    }

    /** Lower-cases ASCII only, so no other letter becomes ASCII (the Kelvin sign is not `k`). */
    fun lowerAscii(text: String): String =
        buildString(text.length) { for (c in text) append(if (c in 'A'..'Z') c + 32 else c) }

    private fun isLabel(label: String): Boolean =
        label.isNotEmpty() && label.length <= MAX_LABEL_BYTES &&
            label.first() != '-' && label.last() != '-' &&
            label.all { it in 'a'..'z' || it in '0'..'9' || it == '-' }

    /**
     * Whether the WHATWG URL host parser would read the last label as a number. Such a host may
     * resolve as an IPv4 address (`0x7f.0.0.1`, `12345`), so it is refused.
     */
    private fun endsInNumber(host: String): Boolean {
        val last = host.substringAfterLast('.')
        if (last.startsWith("0x")) return last.drop(2).all { it in '0'..'9' || it in 'a'..'f' }
        return last.all { it in '0'..'9' }
    }
}
