package dev.framebind.plugin.https

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NoLoggingSourceTest {
    @Test
    fun noLoggingCallInTheSources() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 5)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }
}
