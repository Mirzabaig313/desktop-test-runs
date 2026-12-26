package dev.framebind.host.plugin

import java.io.File

/**
 * Tests only (`:host`'s test fixtures; never in the app): the no-logging check of a plugin
 * module's Kotlin half. Kotlin never logs (rule 7), so each plugin module's `NoLoggingSourceTest`
 * reads every source of its `src/main` through [loggingCalls] and expects none. The module's
 * build file declares `src/main` as an input of its test task, so an edit of a source runs the
 * check again. The test JVM runs in the module folder, so `src/main` is relative to it.
 */
object MainSources {
    /** The logging calls looked for, as patterns over code with its comments stripped. */
    val FORBIDDEN_LOGGING = listOf(
        Regex("android\\.util\\.Log\\b"),
        Regex("\\bLog\\.[a-z]+\\("),
        Regex("\\bprintln\\s*\\("),
        Regex("\\bprint\\s*\\("),
        Regex("printStackTrace"),
        Regex("System\\.(out|err)"),
    )

    /**
     * Every `.kt` and `.java` file under the module's `src/main`.
     *
     * @throws IllegalStateException when `src/main` is not a folder of the working folder.
     */
    fun files(): List<File> {
        val root = File("src/main")
        check(root.isDirectory) { "src/main not found from ${File(".").absolutePath}" }
        return root.walkTopDown()
            .filter { it.isFile && (it.extension == "kt" || it.extension == "java") }
            .toList()
    }

    /** `"<file name>: <pattern>"` for each pattern of [FORBIDDEN_LOGGING] each of [files] holds. */
    fun loggingCalls(files: List<File> = files()): List<String> =
        files.flatMap { file -> loggingIn(file.readText()).map { "${file.name}: $it" } }

    /** The patterns of [FORBIDDEN_LOGGING] that [code] holds once its comments are stripped. */
    fun loggingIn(code: String): List<String> {
        val stripped = stripComments(code)
        return FORBIDDEN_LOGGING.filter { it.containsMatchIn(stripped) }.map { it.pattern }
    }

    /**
     * [text] without its comments, and nothing else: a string, raw string or char literal is
     * copied as code, so a comment opener inside one (`"https://"`) starts no comment and the
     * rest of its line is still scanned. A literal's text stays in the result: a logging name
     * inside a string is reported too, which errs on the strict side.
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
