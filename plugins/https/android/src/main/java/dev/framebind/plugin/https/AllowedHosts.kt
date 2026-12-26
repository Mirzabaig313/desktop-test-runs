package dev.framebind.plugin.https

/**
 * The hosts and ports a request may go to, each pair once: the Kotlin twin of the Rust half's
 * checked host list (`config/mod.rs`, `check_hosts`), with the same grammar ([HostGrammar]).
 * Holds names and ports only, never a request.
 */
internal class AllowedHosts private constructor(private val pairs: List<HostPort>) {
    /** One allowed host, lower case, and its port. */
    private data class HostPort(val host: String, val port: Int)

    /**
     * Whether [host], already lower case, and [port] are one of the allowed pairs exactly. The
     * port is a `Long`, the wire's `u32`, so no value is narrowed before it is compared.
     */
    fun allows(host: String, port: Long): Boolean =
        pairs.any { it.host == host && it.port.toLong() == port }

    /** The pair count only. */
    override fun toString(): String = "AllowedHosts(${pairs.size})"

    companion object {
        /** The message of the set constructor's refusal; it names no entry. */
        const val REFUSED_MESSAGE =
            "allowedHosts must hold 1 to ${HttpsPlugin.MAX_ALLOWED_HOSTS} entries, each a " +
                "lower-case host or host:port, " +
                "no two the same"

        /**
         * [entries] as allowed pairs, or null when the list is empty, holds more than
         * [HttpsPlugin.MAX_ALLOWED_HOSTS] entries, an entry that is not `host` or `host:port`
         * ([HostGrammar.parseEntry]), or two entries of one pair (`host` and `host:443`).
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

        /** [parse], throwing [IllegalArgumentException] with [REFUSED_MESSAGE] on a refusal. */
        fun of(entries: Collection<String>): AllowedHosts =
            parse(entries) ?: throw IllegalArgumentException(REFUSED_MESSAGE)

        /**
         * The meta-data form's value, entries split at each `,` with nothing trimmed, so a space
         * beside a comma is part of an entry and refuses it; null for no value or a refused one.
         */
        fun fromMetaData(value: String?): AllowedHosts? = value?.let { parse(it.split(',')) }
    }
}

/**
 * The host and port grammar of an allowed-host entry, the twin of the Rust half's
 * `config/host.rs`: every character class is ASCII, never the platform's Unicode one, so the two
 * halves accept the same strings.
 */
internal object HostGrammar {
    /** The port of an entry that names none. */
    const val HTTPS_PORT = 443

    /** The longest host name, in bytes (RFC 1035); Rust twin `MAX_HOST_BYTES`. */
    const val MAX_HOST_BYTES = 253

    /** The longest label of a host name, in bytes (RFC 1035); Rust twin `MAX_LABEL_BYTES`. */
    const val MAX_LABEL_BYTES = 63

    /** The most digits of a port: 65535 has five. */
    private const val MAX_PORT_DIGITS = 5

    /** The largest TCP port. */
    private const val MAX_PORT = 65_535

    /**
     * An entry, `host` or `host:port`, as its host and port, or null when either part is
     * refused. The host is split off at the first `:`; `host` alone means [HTTPS_PORT].
     */
    fun parseEntry(entry: String): Pair<String, Int>? {
        val colon = entry.indexOf(':')
        val host = if (colon < 0) entry else entry.substring(0, colon)
        val port = if (colon < 0) HTTPS_PORT else parsePort(entry.substring(colon + 1))
        return if (port != null && isHost(host)) host to port else null
    }

    /**
     * Whether [host] is a lower-case DNS name: 1 to [MAX_HOST_BYTES] bytes of dot-separated
     * labels ([isLabel]) whose last label is not a number ([endsInNumber]). An upper-case letter
     * is refused; a caller compares a URL's host after [lowerAscii].
     */
    fun isHost(host: String): Boolean {
        if (host.isEmpty() || host.length > MAX_HOST_BYTES) return false
        return host.split('.').all(::isLabel) && !endsInNumber(host)
    }

    /**
     * A port: 1 to [MAX_PORT_DIGITS] ASCII digits, no leading zero, 1 to [MAX_PORT]. Read digit
     * by digit, since the platform's number parsers take a `+` and other scripts' digits.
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

    /**
     * [text] with `A` to `Z` lower-cased and every other character kept, so a non-ASCII letter
     * never becomes an ASCII one (the Kelvin sign is not `k` here) and fails [isHost].
     */
    fun lowerAscii(text: String): String =
        buildString(text.length) { for (c in text) append(if (c in 'A'..'Z') c + 32 else c) }

    /** One label: 1 to [MAX_LABEL_BYTES] of `a-z`, `0-9` and `-`, no `-` at either end. */
    private fun isLabel(label: String): Boolean =
        label.isNotEmpty() && label.length <= MAX_LABEL_BYTES &&
            label.first() != '-' && label.last() != '-' &&
            label.all { it in 'a'..'z' || it in '0'..'9' || it == '-' }

    /**
     * Whether the last label is a number as the WHATWG URL standard's host parser reads one:
     * digits only, or `0x` with hex digits only (none counts too). A resolver may read such a
     * host as an IPv4 address (`10.0.0.1`, `0x7f.0.0.1`, `12345`), so it is refused.
     */
    private fun endsInNumber(host: String): Boolean {
        val last = host.substringAfterLast('.')
        if (last.startsWith("0x")) return last.drop(2).all { it in '0'..'9' || it in 'a'..'f' }
        return last.all { it in '0'..'9' }
    }
}
