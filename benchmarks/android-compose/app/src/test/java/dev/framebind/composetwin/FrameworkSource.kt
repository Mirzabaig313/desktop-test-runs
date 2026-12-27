package dev.framebind.composetwin

import java.io.File

/**
 * The framework's own sources, which the token and fixture tests read: a value copied into the
 * twin fails a test when it differs from the file it was copied from.
 */
object FrameworkSource {
    /** [path] (relative to the repository's root), found by walking up from the test's working folder. */
    fun read(path: String): String {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isFile) return f.readText()
            dir = dir.parentFile
        }
        error("$path not found above the test's working directory")
    }

    /** The number of `const NAME: f32 = 12.0;` in [source]. */
    fun f32(source: String, name: String): Float {
        val found = Regex("""const $name: f32 = ([\d.]+);""").find(source) ?: error("no const $name")
        return found.groupValues[1].toFloat()
    }

    /** The statement `const NAME: ... = ...;` of [source], to its closing `;` at a line's end. */
    fun statement(source: String, name: String): String {
        val start = source.indexOf("const $name:")
        check(start >= 0) { "no const $name" }
        return source.substring(start, source.indexOf(";\n", start))
    }

    /** The numbers among the arguments of the first `Type::new(...)` call in [statement]. */
    fun newArgs(statement: String): List<Float> {
        val open = statement.indexOf("::new(") + "::new(".length
        val args = statement.substring(open, statement.indexOf(")", open))
        return args.split(",").mapNotNull { it.trim().toFloatOrNull() }
    }
}
