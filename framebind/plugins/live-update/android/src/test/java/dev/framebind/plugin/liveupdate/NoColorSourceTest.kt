package dev.framebind.plugin.liveupdate

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A requested color or colorization would make the notification ineligible for promotion. Journey
 * colors come from the app's content and are allowed.
 */
class NoColorSourceTest {
    private fun source(name: String): String {
        val file = File("src/main/java/dev/framebind/plugin/liveupdate/$name")
        assertTrue("$name not found from ${File(".").absolutePath}", file.isFile)
        return stripComments(file.readText())
    }

    private fun stripComments(text: String): String =
        text.replace(Regex("/\\*.*?\\*/", RegexOption.DOT_MATCHES_ALL), "")
            .lines().joinToString("\n") { it.substringBefore("//") }

    @Test
    fun theBuilderAsksForNoColorizedNotification() {
        val code = source("AndroidNotifications.kt")
        assertTrue(code.contains(".setColorized(false)"))
        assertFalse(code.contains("setColorized(true)"))
        assertEquals(1, Regex("setColorized\\(").findAll(code).count())
    }

    @Test
    fun theBuilderSetsNoColor() {
        assertFalse(source("AndroidNotifications.kt").contains("setColor("))
        assertFalse(source("PromotedNotifications.kt").contains("setColorized("))
    }

    @Test
    fun onlySegmentsAndPointsGetAColor() {
        val code = source("PromotedNotifications.kt")
        val calls = Regex("[\\w.]*setColor\\(").findAll(code).map { it.value }.toList()
        assertEquals(listOf("platform.setColor(", "platform.setColor("), calls)
    }

    @Test
    fun noOtherPlatformFileSetsAColor() {
        for (name in listOf("AndroidPlatform.kt", "LiveUpdatePlugin.kt")) {
            assertFalse(name, source(name).contains("setColor"))
        }
    }
}
