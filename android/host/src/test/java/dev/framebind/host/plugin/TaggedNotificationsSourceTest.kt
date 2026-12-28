package dev.framebind.host.plugin

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Reads the source, since the JVM tests have no `NotificationManager`. */
class TaggedNotificationsSourceTest {
    private val file = File("src/main/java/dev/framebind/host/plugin/TaggedNotifications.kt")
    private val code = MainSources.stripComments(file.readText())

    private fun count(part: String) = code.split(part).size - 1

    @Test
    fun everyPostUsesTheApplicationsManager() {
        assertEquals(1, count("val application: Context = context.applicationContext"))
        assertEquals(1, count("val manager: NotificationManager = managerOf(application)"))
        assertEquals(1, count("getSystemService("))
    }

    @Test
    fun everyRemovalHasAManagerThatNothingKeeps() {
        val made = code.substringAfter("override fun canceller()").substringBefore("\n    }")
        val fresh = "val fresh = managerOf(application.createAttributionContext(null))"
        assertTrue(made.contains(fresh))
        assertEquals(1, count("createAttributionContext"))
        assertEquals("manager and application alone are fields", 2,
            Regex("(?m)^    (private )?val ").findAll(code).count())
    }

    @Test
    fun everyCallHasTheTag() {
        assertEquals(1, count("manager.notify(tag, id, notification)"))
        assertEquals(1, count("fresh.cancel(tag, id)"))
        assertEquals(2, count(".cancel("))
        assertEquals(2, count("it.tag == tag"))
        assertFalse("the app's own are not touched", code.contains("cancelAll"))
    }

    @Test
    fun thePostingManagerLearnsOfEachCancel() {
        val sure = code.indexOf("fresh.cancel(tag, id)")
        assertTrue(sure in 0 until code.indexOf("            manager.cancel(tag, id)"))
    }

    @Test
    fun theRoomIsTheWholeApps() {
        assertEquals(1, count("val all = manager.activeNotifications"))
        val room = "all.size < mostAt(Build.VERSION.SDK_INT) || " +
            "all.any { it.tag == tag && it.id == id }"
        assertEquals(1, count(room))
        assertEquals(listOf(25, 50, 50), listOf(30, 31, 36).map(TaggedNotifications::mostAt))
    }

    @Test
    fun nothingIsLogged() =
        assertEquals(emptyList<String>(), MainSources.loggingCalls(listOf(file)))
}
