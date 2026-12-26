package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: the plugin carries
 * the text of a live update, and Kotlin never logs (rule 7). The check is `:host`'s [MainSources]:
 * comments are stripped, and nothing else, so a call after a literal that holds `//` on the same
 * line is seen.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 9)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }
}
