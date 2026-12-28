package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NoLoggingSourceTest {
    @Test
    fun noLoggingInTheModule() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 3)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }
}
