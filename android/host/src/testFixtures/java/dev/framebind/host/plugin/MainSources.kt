package dev.framebind.host.plugin

import java.io.File

/**
 * For tests: checks that a plugin module's Kotlin half never logs. Each module's
 * `NoLoggingSourceTest` expects [loggingCalls] to be empty. The module's build file has to declare
 * `src/main` as an input of its test task.
 */
object MainSources {
    /** Patterns over code without its comments. */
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
     * @throws IllegalStateException when the working folder has no `src/main`.
     */
    fun files(): List<File> {
        val root = File("src/main")
        check(root.isDirectory) { "src/main not found from ${File(".").absolutePath}" }
        return root.walkTopDown()
            .filter { it.isFile && (it.extension == "kt" || it.extension == "java") }
            .toList()
    }

    /** `"<file name>: <pattern>"` for each logging call in [files]. */
    fun loggingCalls(files: List<File> = files()): List<String> =
        files.flatMap { file -> loggingIn(file.readText()).map { "${file.name}: $it" } }

    /** The patterns of [FORBIDDEN_LOGGING] that [code] holds outside its comments. */
    fun loggingIn(code: String): List<String> {
        val stripped = stripComments(code)
        return FORBIDDEN_LOGGING.filter { it.containsMatchIn(stripped) }.map { it.pattern }
    }

    /**
     * [text] without its comments. Literals stay, so `"https://"` starts no comment. A logging call
     * written inside a string is therefore reported too.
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

    private fun lineEnd(text: String, from: Int): Int =
        text.indexOf('\n', from).let { if (it < 0) text.length else it }

    /** The index just past the next [marker], or the end of [text]. */
    private fun after(text: String, marker: String, from: Int): Int =
        text.indexOf(marker, from).let { if (it < 0) text.length else it + marker.length }

    /** The index just past the literal that starts at [start]. */
    private fun literalEnd(text: String, start: Int): Int {
        val quote = text[start]
        var i = start + 1
        while (i < text.length && text[i] != quote && text[i] != '\n') {
            i += if (text[i] == '\\') 2 else 1
        }
        return minOf(i + 1, text.length)
    }
}
