package dev.framebind.host.plugin

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Reads the source, since the JVM tests cannot build a notification. */
class NotificationPartsSourceTest {
    private val file = File("src/main/java/dev/framebind/host/plugin/NotificationParts.kt")
    private val code = MainSources.stripComments(file.readText())

    @Test
    fun thePublicVersionHoldsTheTitleAlone() {
        val body = code.substringAfter("fun publicVersion(").substringBefore(".build()")
        val calls = Regex("\\.set\\w+\\(").findAll(body).map { it.value }.toList()
        assertEquals(listOf(".setSmallIcon(", ".setContentTitle("), calls)
    }

    @Test
    fun eachModeSetsItsOwnVisibility() {
        for (mode in listOf("Secret", "Private", "Public")) {
            val line = "Visibility.$mode -> Notification.VISIBILITY_${mode.uppercase()}"
            assertTrue(mode, code.contains(line))
        }
        assertEquals(1, Regex("setVisibility\\(visibility\\(").findAll(code).count())
    }

    @Test
    fun noPartSetsAColorOrLogs() {
        assertFalse(code.contains("setColor"))
        assertEquals(emptyList<String>(), MainSources.loggingCalls(listOf(file)))
    }
}
