package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

/**
 * A PICK request as read: its types, or why it is refused. The layout is in
 * `plugins/file-picker/wire-vectors.txt`: a `u8` version, then a list of `str` types.
 */
internal sealed class RequestRead {
    /** The types to offer, in order; empty for any file. */
    class Types(val types: List<String>) : RequestRead()

    /** A type outside the grammar or its limit, or more than [FilePickerPlugin.MAX_TYPES]. */
    data object BadType : RequestRead()

    /** The request does not decode: another version, a cut message, bytes left over. */
    data object Malformed : RequestRead()

    companion object {
        /** The version byte that starts every message. Rust twin `wire::VERSION`. */
        const val VERSION = 1

        /**
         * Reads [payload] strictly: a message that does not decode is [Malformed], and one with
         * more than [FilePickerPlugin.MAX_TYPES] types or a type outside the grammar is
         * [BadType]. The count is judged as soon as it is read, so a forged count allocates
         * nothing; every other field is read before a type is judged. A type is read as bytes,
         * so one that is not UTF-8 is a type outside the grammar.
         */
        fun of(payload: ByteArray): RequestRead {
            val raw = try {
                val r = MessageReader(payload)
                if (r.u8() != VERSION) return Malformed
                val count = r.listLen(U32_BYTES)
                if (count > FilePickerPlugin.MAX_TYPES) return BadType
                val types = List(count) { r.bytes() }
                r.finish()
                types
            } catch (e: DecodeException) {
                return Malformed
            }
            // ISO-8859-1 maps each byte to one char, so a byte past ASCII fails the grammar.
            val types = raw.map { String(it, Charsets.ISO_8859_1) }
            return if (types.all(FileTypes::isTypePattern)) Types(types) else BadType
        }

        private const val U32_BYTES = 4
    }
}

/**
 * What the picker is started with: `ACTION_OPEN_DOCUMENT` and `CATEGORY_OPENABLE` (documents
 * that open as a stream), [type] (the one type, or `*`/`*` for none or several) and
 * [mimeTypes] (`EXTRA_MIME_TYPES`, only when more than one type is offered). A plain value, so
 * the JVM tests read what the platform's `Intent` is built from.
 */
internal class OpenDocumentRequest(val types: List<String>) {
    val action: String = Intent.ACTION_OPEN_DOCUMENT
    val category: String = Intent.CATEGORY_OPENABLE
    val type: String = types.singleOrNull() ?: ANY_TYPE
    val mimeTypes: List<String>? = if (types.size > 1) types else null

    private companion object {
        const val ANY_TYPE = "*/*"
    }
}

/**
 * The one type grammar of the wire, the Rust half's `is_type_pattern` and `is_file_type`: a
 * type is `type/subtype` in lower case, each part one or more of `a-z`, `0-9` and
 * ``! # $ % & ' + - . ^ _ ` | ~``, or `*` alone as the subtype or as both parts, at most
 * [FilePickerPlugin.MAX_TYPE_BYTES]; a file's type has no `*`.
 */
internal object FileTypes {
    /** The type sent for a file whose type the platform does not give, or gives outside it. */
    const val OCTET_STREAM = "application/octet-stream"

    private const val TYPE_PUNCTUATION = "!#$%&'+-.^_`|~"

    /** Whether [text] is a type a request may offer: wildcards included. */
    fun isTypePattern(text: String): Boolean {
        if (text.length > FilePickerPlugin.MAX_TYPE_BYTES) return false
        val slash = text.indexOf('/')
        if (slash < 0) return false
        val main = text.substring(0, slash)
        val sub = text.substring(slash + 1)
        return when {
            main == "*" -> sub == "*"
            sub == "*" -> isPart(main)
            else -> isPart(main) && isPart(sub)
        }
    }

    /**
     * The type a reply carries for the platform's [raw] type: lower-cased in ASCII, then kept
     * when it is a type with no `*`, else [OCTET_STREAM]. Parameters are not stripped: a type
     * with `;` is outside the grammar.
     */
    fun fileType(raw: String?): String {
        if (raw == null) return OCTET_STREAM
        val lower = buildString(raw.length) {
            for (c in raw) append(if (c in 'A'..'Z') c + ('a' - 'A') else c)
        }
        return if ('*' !in lower && isTypePattern(lower)) lower else OCTET_STREAM
    }

    /** One or more type characters; a second `/` is not one, so `a/b/c` is refused. */
    private fun isPart(text: String): Boolean =
        text.isNotEmpty() &&
            text.all { it in 'a'..'z' || it in '0'..'9' || it in TYPE_PUNCTUATION }
}
