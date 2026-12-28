package dev.framebind.composetwin

import java.io.File

object FrameworkSource {
    fun read(path: String): String {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isFile) return f.readText()
            dir = dir.parentFile
        }
        error("$path not found above the test's working directory")
    }

    fun f32(source: String, name: String): Float {
        val found = Regex("""const $name: f32 = ([\d.]+);""").find(source) ?: error("no const $name")
        return found.groupValues[1].toFloat()
    }

    fun statement(source: String, name: String): String {
        val start = source.indexOf("const $name:")
        check(start >= 0) { "no const $name" }
        return source.substring(start, source.indexOf(";\n", start))
    }

    fun newArgs(statement: String): List<Float> {
        val open = statement.indexOf("::new(") + "::new(".length
        val args = statement.substring(open, statement.indexOf(")", open))
        return args.split(",").mapNotNull { it.trim().toFloatOrNull() }
    }
}
