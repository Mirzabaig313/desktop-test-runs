package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs, and that none
 * takes the text of an exception, which can name a key, a file or a path. The build file declares
 * `src/main` as an input of the test task, so an edit of a source runs this test again.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 12)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }

    @Test
    fun noTextOfAnExceptionIsRead() {
        val reads =
            Regex("""\b(e|failure|cause|inner|ignored)\.(message|localizedMessage|toString)""")
        for (file in MainSources.files()) {
            val code = MainSources.stripComments(file.readText())
            assertEquals(file.name, null, reads.find(code)?.value)
        }
    }
}
