package dev.framebind.nativetwin

import java.io.File

/**
 * Reads files of the framebind tree for the tests that compare the twin with the framework's
 * sources. Gradle runs the twin's tests with the module folder as the working directory, so
 * the file is found by walking up from there.
 *
 * The `.rs` files the tests read are declared as inputs of the test task in
 * `app/build.gradle.kts`, so an edit to one of them alone reruns the tests. A new `.rs` file
 * read here goes on that list too.
 */
object RepoSource {
    /** The file at [path] (relative to the repository's root), read whole. */
    fun read(path: String): String {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isFile) return f.readText()
            dir = dir.parentFile
        }
        error("$path not found above the test's working directory")
    }

    /**
     * Rust or Kotlin code as tokens to match: comments (`//`, `///`, `//!`, `/* */`) removed,
     * every white space outside string and char literals removed, and a comma before a closing
     * bracket dropped. A reformat or a comment between two calls does not change it, and text
     * that only a comment still quotes is not in it.
     */
    fun code(path: String): String = squeeze(read(path))

    /** [code]'s rules applied to a text (also to the fragments a test looks for). */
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

    /** [found] + [skip], or the end of [src] when [found] is -1 (an unclosed comment). */
    private fun endOr(src: String, found: Int, skip: Int): Int =
        if (found < 0) src.length else found + skip

    /**
     * Copies the string literal starting at [start] (escapes kept); returns the index after it.
     */
    private fun copyString(src: String, start: Int, out: StringBuilder): Int {
        var i = start + 1
        while (i < src.length && src[i] != '"') i += if (src[i] == '\\') 2 else 1
        return copyTo(src, start, minOf(i + 1, src.length), out)
    }

    /** The end of a char literal (`'@'`, `'\n'`) at [start], or 0 for a lifetime. */
    private fun charLiteralEnd(src: String, start: Int): Int {
        val close = if (src.getOrNull(start + 1) == '\\') start + 3 else start + 2
        return if (src.getOrNull(close) == '\'') close + 1 else 0
    }

    private fun copyTo(src: String, start: Int, end: Int, out: StringBuilder): Int {
        out.append(src, start, end)
        return end
    }
}
