package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.MainSources
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/**
 * Reads the Android code that builds the notification, which the JVM tests cannot run, and checks
 * that the icon, the launch intent and the lock screen's part come from `:host`'s
 * `NotificationParts`, whose own tests hold them to one lookup and an intent nobody can change.
 */
class SharedPartsSourceTest {
    private val code = MainSources.stripComments(
        File("src/main/java/dev/framebind/plugin/liveupdate/AndroidNotifications.kt").readText(),
    )

    private fun count(call: String) = code.split(call).size - 1

    @Test
    fun theNotificationIsBuiltFromTheSharedParts() {
        assertEquals(1, count("parts.builder(CHANNEL_ID, plan.title)"))
        assertEquals(1, count("parts.openAppOnTap(builder)"))
        val lockScreen = "builder, CHANNEL_ID, plan.visibility, plan.publicTitle"
        assertEquals(1, count("parts.setVisibility($lockScreen)"))
    }

    @Test
    fun noPartIsBuiltHere() {
        for (call in listOf("PendingIntent", "setSmallIcon", "setPublicVersion")) {
            assertFalse(call, code.contains(call))
        }
        assertEquals(1, count("setVisibility("))
        assertEquals(0, count("Notification.Builder("))
    }

    @Test
    fun theNotificationStaysOnThePhone() = assertEquals(1, count(".setLocalOnly(true)"))
}
