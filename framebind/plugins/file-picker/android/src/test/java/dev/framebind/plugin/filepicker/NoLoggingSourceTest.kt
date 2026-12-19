package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: Kotlin never
 * logs (rule 7). The check is `:host`'s [MainSources]: comments are stripped, and nothing else,
 * so a call after a literal that holds `//` on the same line is seen. The build file declares
 * `src/main` as an input of the test task, so an edit of a source runs this test again.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 4)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }

    @Test
    fun aLogCallWouldBeSeen() {
        val loggingIn = MainSources::loggingIn
        assertEquals(listOf("\\bLog\\.[a-z]+\\("), loggingIn("Log.w(\"picker\", name)"))
        assertEquals(listOf("printStackTrace"), loggingIn("e.printStackTrace()"))
    }
}
