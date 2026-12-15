package dev.framebind.plugin.https

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: the plugin
 * carries URLs, tokens and bodies, and Kotlin never logs (rule 7). Comments are stripped, and
 * nothing else: a call after a URL literal on the same line is seen. The build file declares
 * `src/main` as an input of the test task, so an edit of a source runs this test again.
 */
class NoLoggingSourceTest {
    /** The logging patterns [code] holds once its comments are stripped. */
    private fun loggingIn(code: String): List<String> {
        val stripped = MainSources.stripComments(code)
        return FORBIDDEN.filter { it.containsMatchIn(stripped) }.map { it.pattern }
    }

    @Test
    fun noLoggingCallInTheSources() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 5)
        val found = files.flatMap { file -> loggingIn(file.readText()).map { "${file.name}: $it" } }
        assertEquals(emptyList<String>(), found)
    }

    @Test
    fun aCallAfterAUrlLiteralIsSeen() {
        val pattern = "\\bprintln\\s*\\("
        assertEquals(listOf(pattern), loggingIn("val u = \"https://a.example/\"; println(u)"))
        assertEquals(listOf(pattern), loggingIn("val c = '/'; val d = '/'; println(c)"))
        assertEquals(listOf(pattern), loggingIn("val r = \"\"\"a//b\"\"\"; println(r)"))
        assertEquals(listOf(pattern), loggingIn("val e = \"a\\\"//\"; println(e)"))
    }

    @Test
    fun aCallInsideACommentIsNotCode() {
        assertEquals(emptyList<String>(), loggingIn("val a = 1 // println(a)"))
        assertEquals(emptyList<String>(), loggingIn("/* println(a)\n */ val a = 1"))
        assertEquals(emptyList<String>(), loggingIn("/** KDoc: println(a). */"))
    }

    private companion object {
        val FORBIDDEN = listOf(
            Regex("android\\.util\\.Log\\b"),
            Regex("\\bLog\\.[a-z]+\\("),
            Regex("\\bprintln\\s*\\("),
            Regex("\\bprint\\s*\\("),
            Regex("printStackTrace"),
            Regex("System\\.(out|err)"),
        )
    }
}

/**
 * The module's `src/main` sources as text, for the checks that read them: the test JVM runs in
 * the module folder.
 */
internal object MainSources {
    /** Every `.kt` and `.java` file under `src/main`. */
    fun files(): List<File> {
        val root = File("src/main")
        assertTrue("src/main not found from ${File(".").absolutePath}", root.isDirectory)
        return root.walkTopDown()
            .filter { it.isFile && (it.extension == "kt" || it.extension == "java") }
            .toList()
    }

    /**
     * [text] without its comments. A string, raw string or char literal is copied as code,
     * so a comment opener inside one (`"https://"`) starts no comment and the rest of its line
     * is still scanned. A literal's text stays in the result: a logging name inside a string
     * is reported too, which errs on the strict side.
     */
    fun stripComments(text: String): String {
        val out = StringBuilder(text.length)
        var i = 0
        while (i < text.length) {
            val end = when {
                text.startsWith("\"\"\"", i) -> after(text, "\"\"\"", i + 3)
                text[i] == '"' || text[i] == '\'' -> literalEnd(text, i)
                text.startsWith("//", i) -> lineEnd(text, i)
                text.startsWith("/*", i) -> after(text, "*/", i + 2)
                else -> i + 1
            }
            val comment = text.startsWith("//", i) || text.startsWith("/*", i)
            if (!comment) out.append(text, i, end)
            i = end
        }
        return out.toString()
    }

    /** The index of the line end after [from], or the end of [text]. */
    private fun lineEnd(text: String, from: Int): Int =
        text.indexOf('\n', from).let { if (it < 0) text.length else it }

    /** The index just past the next [marker] from [from], or the end of [text]. */
    private fun after(text: String, marker: String, from: Int): Int =
        text.indexOf(marker, from).let { if (it < 0) text.length else it + marker.length }

    /** The index just past the quoted literal that starts at [start], escapes skipped. */
    private fun literalEnd(text: String, start: Int): Int {
        val quote = text[start]
        var i = start + 1
        while (i < text.length && text[i] != quote && text[i] != '\n') {
            i += if (text[i] == '\\') 2 else 1
        }
        return minOf(i + 1, text.length)
    }
}
