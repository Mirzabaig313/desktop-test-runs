package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: the plugin carries
 * the texts of notifications, and Kotlin never logs. None takes the text of an exception either.
 * The build file declares `src/main` as an input of the test task.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 13)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }

    @Test
    fun noTextOfAnExceptionIsRead() {
        val reads = Regex("""\be\.(message|localizedMessage|toString)""")
        for (file in MainSources.files()) {
            val code = MainSources.stripComments(file.readText())
            assertEquals(file.name, null, reads.find(code)?.value)
        }
    }
}
