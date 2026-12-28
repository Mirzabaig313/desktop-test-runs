package dev.framebind.composetwin

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LaunchIntentSourceTest {
    private val code: String

    init {
        val file = File("src/main/java/dev/framebind/composetwin/LiveUpdateNotifications.kt")
        assertTrue("not found from ${File(".").absolutePath}", file.isFile)
        code = file.readText()
            .replace(Regex("/\\*.*?\\*/", RegexOption.DOT_MATCHES_ALL), "")
            .lines().joinToString("\n") { it.substringBefore("//") }
    }

    @Test
    fun theLaunchIntentIsOneKeptValue() {
        val kept = Regex(
            "val launchIntent\\b[^=]*by lazy \\{(.*?)\\n    \\}",
            RegexOption.DOT_MATCHES_ALL,
        ).find(code)
        assertTrue("no kept launchIntent", kept != null)
        val body = kept!!.groupValues[1]
        assertTrue(body.contains("getLaunchIntentForPackage("))
        assertTrue(body.contains("PendingIntent.getActivity("))
    }

    @Test
    fun eachCallIsMadeInOnePlaceOnly() {
        assertEquals(1, Regex("getLaunchIntentForPackage\\(").findAll(code).count())
        assertEquals(1, Regex("PendingIntent\\.getActivity\\(").findAll(code).count())
        assertFalse(code.contains("contentIntent()"))
    }

    @Test
    fun theKeptIntentStaysImmutable() {
        assertEquals(1, Regex("FLAG_IMMUTABLE").findAll(code).count())
        assertFalse(code.contains("FLAG_MUTABLE"))
    }

    @Test
    fun theBuilderUsesTheKeptIntent() {
        assertEquals(1, Regex("launchIntent\\?\\.let \\{ builder\\.setContentIntent\\(it\\) \\}")
            .findAll(code).count())
    }
}
