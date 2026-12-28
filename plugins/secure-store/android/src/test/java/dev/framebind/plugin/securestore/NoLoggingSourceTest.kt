package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** No source logs or reads an exception's text, which can name a key or path. */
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
