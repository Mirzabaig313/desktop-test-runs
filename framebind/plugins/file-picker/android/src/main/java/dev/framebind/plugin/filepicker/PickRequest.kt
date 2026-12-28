package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

internal sealed class RequestRead {
    class Types(val types: List<String>) : RequestRead()

    data object BadType : RequestRead()

    data object Malformed : RequestRead()

    companion object {
        const val VERSION = 1

        /**
         * The type count is checked as soon as it is read, so a forged count allocates nothing. A
         * type is read as bytes, so invalid UTF-8 is a bad type rather than a malformed message.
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
            // ISO-8859-1 maps each byte to one char, so non-ASCII fails the grammar.
            val types = raw.map { String(it, Charsets.ISO_8859_1) }
            return if (types.all(FileTypes::isTypePattern)) Types(types) else BadType
        }

        private const val U32_BYTES = 4
    }
}

/** What the picker is started with, as a plain value for the tests. */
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
 * `type/subtype` in lower case, or `*` for the subtype or both. A file's type has no `*`. Same
 * grammar as the Rust half.
 */
internal object FileTypes {
    const val OCTET_STREAM = "application/octet-stream"

    private const val TYPE_PUNCTUATION = "!#$%&'+-.^_`|~"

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
     * Lower-cases [raw] and keeps it if it is a type without `*`. Parameters are not stripped, so a
     * type with `;` becomes [OCTET_STREAM].
     */
    fun fileType(raw: String?): String {
        if (raw == null) return OCTET_STREAM
        val lower = buildString(raw.length) {
            for (c in raw) append(if (c in 'A'..'Z') c + ('a' - 'A') else c)
        }
        return if ('*' !in lower && isTypePattern(lower)) lower else OCTET_STREAM
    }

    private fun isPart(text: String): Boolean =
        text.isNotEmpty() &&
            text.all { it in 'a'..'z' || it in '0'..'9' || it in TYPE_PUNCTUATION }
}
