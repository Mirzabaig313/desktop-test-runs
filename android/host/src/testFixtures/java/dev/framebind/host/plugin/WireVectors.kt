package dev.framebind.host.plugin

import java.io.ByteArrayOutputStream
import java.io.File

/**
 * For tests: reads a plugin's `wire-vectors.txt`, which its Rust and Kotlin tests share. The plugin
 * module applies `android/gradle/wire-vectors.gradle.kts`, which passes the file's path in the
 * system property [PROPERTY].
 */
object WireVectors {
    /** The system property with the file's path. */
    const val PROPERTY = "framebind.wireVectors"

    /**
     * The text of the file.
     *
     * @throws IllegalStateException when [PROPERTY] is not set or names no file.
     */
    fun text(): String {
        val path = System.getProperty(PROPERTY)
            ?: error("$PROPERTY is not set: the module applies wire-vectors.gradle.kts")
        val file = File(path)
        check(file.isFile) { "$path not found from ${File(".").absolutePath}" }
        return file.readText(Charsets.UTF_8)
    }

    /** A line `method => middle => last`. */
    class Line(val method: String, val middle: String, val last: String)

    /** The lines before `# invalid`, and those after it. */
    class Sections(val valid: List<Line>, val invalid: List<Line>)

    /**
     * The vector lines of [text]. Blank lines and other `#` lines are skipped.
     *
     * @throws IllegalArgumentException for a line that has not three parts.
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
     * 64 MiB, so that a mistyped `{n}` fails and does not use up the memory. Equal to
     * `MAX_EXPANDED_BYTES` in `framebind-test`.
     */
    const val MAX_EXPANDED_BYTES = 64 * 1024 * 1024

    /**
     * The bytes of plain lowercase hex.
     *
     * @throws IllegalArgumentException for any other character or an odd number of digits.
     */
    fun hexBytes(hex: String): ByteArray = readHex(hex, repeats = false)

    /**
     * The bytes of a hex field: `-` for none, and `{n}` after a byte to repeat it, n times in all.
     *
     * @throws IllegalArgumentException as [hexBytes], and for a bad or too large `{n}`.
     */
    fun hexField(value: String): ByteArray =
        if (value == "-") ByteArray(0) else readHex(value, repeats = true)

    /** [bytes] as a hex field, without `{n}`. */
    fun hexText(bytes: ByteArray): String =
        if (bytes.isEmpty()) "-" else bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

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

    private fun repeatCount(digits: String): Int {
        require(digits.isNotEmpty() && digits.all { it in '0'..'9' }) { "a bad repeat count" }
        val count = digits.toIntOrNull() ?: throw IllegalArgumentException("a repeat too large")
        require(count >= 1) { "a repeat count of 0" }
        return count
    }

    private fun digit(c: Char): Int = when (c) {
        in '0'..'9' -> c - '0'
        in 'a'..'f' -> c - 'a' + 10
        else -> throw IllegalArgumentException("not a lowercase hex digit")
    }
}
