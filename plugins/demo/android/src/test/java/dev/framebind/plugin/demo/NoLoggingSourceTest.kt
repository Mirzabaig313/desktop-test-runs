package dev.framebind.plugin.demo

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: Kotlin never logs
 * (rule 7). The check is `:host`'s [MainSources]: comments are stripped, and nothing else, so a
 * call after a literal that holds `//` on the same line is seen.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 1)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }
}
