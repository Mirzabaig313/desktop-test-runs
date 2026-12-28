package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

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
