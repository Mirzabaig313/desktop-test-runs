package dev.framebind.nativetwin

import java.io.File

object RepoSource {
    fun read(path: String): String {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isFile) return f.readText()
            dir = dir.parentFile
        }
        error("$path not found above the test's working directory")
    }

    fun code(path: String): String = squeeze(read(path))

    fun squeeze(src: String): String {
        val out = StringBuilder(src.length)
        var i = 0
        while (i < src.length) {
            val c = src[i]
            i = when {
                src.startsWith("//", i) -> endOr(src, src.indexOf('\n', i), 0)
                src.startsWith("/*", i) -> endOr(src, src.indexOf("*/", i + 2), 2)
                c == '"' -> copyString(src, i, out)
                c == '\'' && charLiteralEnd(src, i) > 0 ->
                    copyTo(src, i, charLiteralEnd(src, i), out)
                c.isWhitespace() -> i + 1
                else -> {
                    out.append(c)
                    i + 1
                }
            }
        }
        return out.toString().replace(",)", ")").replace(",]", "]").replace(",}", "}")
    }

    private fun endOr(src: String, found: Int, skip: Int): Int =
        if (found < 0) src.length else found + skip

    private fun copyString(src: String, start: Int, out: StringBuilder): Int {
        var i = start + 1
        while (i < src.length && src[i] != '"') i += if (src[i] == '\\') 2 else 1
        return copyTo(src, start, minOf(i + 1, src.length), out)
    }

    private fun charLiteralEnd(src: String, start: Int): Int {
        val close = if (src.getOrNull(start + 1) == '\\') start + 3 else start + 2
        return if (src.getOrNull(close) == '\'') close + 1 else 0
    }

    private fun copyTo(src: String, start: Int, end: Int, out: StringBuilder): Int {
        out.append(src, start, end)
        return end
    }
}
