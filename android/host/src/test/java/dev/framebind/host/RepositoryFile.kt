package dev.framebind.host

import java.io.File

/** A file of the repository, found by its path from the root above the test's working folder. */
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
