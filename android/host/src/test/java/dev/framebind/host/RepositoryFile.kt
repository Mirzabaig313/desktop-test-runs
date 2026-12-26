package dev.framebind.host

import java.io.File

/**
 * One file of the repository, for the tests that read the other side's source: its path from
 * the `framebind/` folder, found above the test's working folder (the `:host` module), and its
 * text.
 */
internal class RepositoryFile(val path: String) {
    val text: String by lazy {
        val start = File(System.getProperty("user.dir") ?: ".").absoluteFile
        val file = generateSequence(start) { it.parentFile }
            .map { it.resolve(path) }
            .firstOrNull { it.isFile }
            ?: error("$path not found above $start")
        file.readText()
    }
}
