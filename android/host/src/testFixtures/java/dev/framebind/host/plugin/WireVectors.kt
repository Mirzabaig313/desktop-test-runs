package dev.framebind.host.plugin

import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Tests only (`:host`'s test fixtures; never in the app): the reader of a plugin's shared wire
 * vectors, `wire-vectors.txt` beside the plugin's `android/` folder. A plugin module applies
 * `android/gradle/wire-vectors.gradle.kts`, which gives its test JVM the file's path in the
 * system property [PROPERTY], relative to the module's folder (the tests' working folder), and
 * declares the file as an input of its test tasks.
 */
object WireVectors {
    /** The system property that holds the file's path; the shared script sets it. */
    const val PROPERTY = "framebind.wireVectors"

    /**
     * The file's text, read as UTF-8.
     *
     * @throws IllegalStateException when [PROPERTY] is not set (the module does not apply the
     * script) or names no file.
     */
    fun text(): String {
        val path = System.getProperty(PROPERTY)
            ?: error("$PROPERTY is not set: the module applies wire-vectors.gradle.kts")
        val file = File(path)
        check(file.isFile) { "$path not found from ${File(".").absolutePath}" }
        return file.readText(Charsets.UTF_8)
    }

    /** One vector line of the three-part format: `method => middle => last`. */
    class Line(val method: String, val middle: String, val last: String)

    /** The lines before the `# invalid` line, and the lines after it. */
    class Sections(val valid: List<Line>, val invalid: List<Line>)

    /**
     * The vector lines of [text] (the file by default), in the three-part format the connectivity,
     * file picker and Live Updates plugins share: `#` lines are comments, blank lines are skipped,
     * the line `# invalid` starts the second section, and every other line is three parts joined
     * by exactly `" => "`.
     *
     * @throws IllegalArgumentException for a line of another number of parts ("bad vector line").
     */
    fun sections(text: String = text()): Sections {
        val valid = ArrayList<Line>()
        val invalid = ArrayList<Line>()
        var inInvalid = false
        for (line in text.lines()) {
            if (line == "# invalid") {
                inInvalid = true
                continue
            }
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" => ")
            require(parts.size == 3) { "bad vector line: $line" }
            (if (inInvalid) invalid else valid) += Line(parts[0], parts[1], parts[2])
        }
        return Sections(valid, invalid)
    }

    /**
     * The longest value a `{n}` may make, in bytes: 64 MiB, twice the largest message of a
     * framework plugin, so a mistyped count fails instead of asking for all the memory there is.
     * The twin of `MAX_EXPANDED_BYTES` in `framebind-test`'s `wire_vectors`.
     */
    const val MAX_EXPANDED_BYTES = 64 * 1024 * 1024

    /**
     * The bytes of plain hex: lowercase digits (`0-9`, `a-f`), two a byte, and nothing else (no
     * `-`, no `{n}`). An empty text is no bytes. The twin of `framebind-test`'s `hex_bytes`.
     *
     * @throws IllegalArgumentException for a character that is not a lowercase digit (an
     * uppercase digit, a sign, a space included) or an odd number of digits.
     */
    fun hexBytes(hex: String): ByteArray = readHex(hex, repeats = false)

    /**
     * The bytes of a hex field of the three-part form: `-` is none, and `{n}` after a byte stands
     * for that byte n times in all (n a decimal count of 1 or more, the value at most
     * [MAX_EXPANDED_BYTES]). Otherwise as [hexBytes]. The twin of `framebind-test`'s `hex_field`.
     *
     * @throws IllegalArgumentException as [hexBytes], and for a malformed or too large `{n}`.
     */
    fun hexField(value: String): ByteArray =
        if (value == "-") ByteArray(0) else readHex(value, repeats = true)

    /**
     * [bytes] as a hex field: lowercase digits, two a byte, and `-` for none; it writes no `{n}`.
     * The twin of `framebind-test`'s `hex_text`.
     */
    fun hexText(bytes: ByteArray): String =
        if (bytes.isEmpty()) "-" else bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    /** The bytes [hex] gives, with `{n}` read only when [repeats] is set. */
    private fun readHex(hex: String, repeats: Boolean): ByteArray {
        val out = ByteArrayOutputStream(hex.length / 2)
        var last = -1
        var i = 0
        while (i < hex.length) {
            if (repeats && hex[i] == '{') {
                val end = hex.indexOf('}', i)
                require(end >= 0) { "a repeat with no closing brace" }
                val count = repeatCount(hex.substring(i + 1, end))
                require(last >= 0) { "a repeat with no byte before it" }
                require(count.toLong() - 1 + out.size() <= MAX_EXPANDED_BYTES) {
                    "a repeat past MAX_EXPANDED_BYTES"
                }
                out.write(ByteArray(count - 1) { last.toByte() })
                i = end + 1
                continue
            }
            require(i + 1 < hex.length) { "odd hex" }
            last = (digit(hex[i]) shl 4) or digit(hex[i + 1])
            out.write(last)
            i += 2
        }
        return out.toByteArray()
    }

    /** The count of a `{n}`: decimal digits only, 1 or more. */
    private fun repeatCount(digits: String): Int {
        require(digits.isNotEmpty() && digits.all { it in '0'..'9' }) { "a bad repeat count" }
        val count = digits.toIntOrNull() ?: throw IllegalArgumentException("a repeat too large")
        require(count >= 1) { "a repeat count of 0" }
        return count
    }

    /** The value of one lowercase hex digit. */
    private fun digit(c: Char): Int = when (c) {
        in '0'..'9' -> c - '0'
        in 'a'..'f' -> c - 'a' + 10
        else -> throw IllegalArgumentException("not a lowercase hex digit")
    }
}
