package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.Visibility
import dev.framebind.host.plugin.WireVectors
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a request becomes: the plan of the post, and the message that an alarm carries. */
class PostPlanTest {
    @Test
    fun thePlanMatchesTheVectorCases() {
        for (line in WireVectors.sections().valid.filter { it.method == "show" }) {
            val wanted = VectorFields(line.middle).notice()
            val plan = PostPlan.of(NoticeRequests.readShow(WireVectors.hexField(line.last)).notice)
            assertEquals("framebind.notifications." + wanted.channel.id, plan.channelId)
            assertEquals(wanted.channel.name, plan.channelName)
            assertEquals(wanted.channel.importance, plan.importance)
            assertEquals(wanted.title, plan.title)
            assertEquals(wanted.text, plan.text)
            assertEquals(wanted.place, plan.place)
        }
    }

    @Test
    fun hiddenIsWhollyOffTheLockScreen() {
        val plan = PostPlan.of(notice(text = "All notes"))
        assertEquals(Visibility.Secret, plan.visibility)
        assertNull(plan.publicTitle)
    }

    @Test
    fun aPublicTitleMakesAPublicVersionOnly() {
        val lock = LockScreen.UnlessUserHides("Backup")
        val plan = PostPlan.of(notice(title = "Three files", lockScreen = lock))
        assertEquals(Visibility.Private, plan.visibility)
        assertEquals("Backup", plan.publicTitle)
        assertEquals("Three files", plan.title)
        assertNull(PostPlan.of(notice(lockScreen = LockScreen.UnlessUserHides(null))).publicTitle)
    }

    @Test
    fun shownIsShownWhole() {
        val plan = PostPlan.of(notice(lockScreen = LockScreen.Shown))
        assertEquals(Visibility.Public, plan.visibility)
        assertNull(plan.publicTitle)
    }

    @Test
    fun anAlarmCarriesTheMessageOfAShow() {
        val notice = notice("Backup", "Now", place = 9, lockScreen = LockScreen.Shown)
        val request = NoticeRequests.readSchedule(RequestWriter.schedule(7, 60_000, notice))
        assertArrayEquals(RequestWriter.show(7, notice), request.message)
        assertFalse(PluginTesting.isZeroFilled(request.message))
    }

    @Test
    fun nothingPrintsAText() {
        val notice = notice(
            title = "Secret title", text = "Secret text",
            channel = NoticeChannel("sync", "Secret name", Importance.Normal),
            lockScreen = LockScreen.UnlessUserHides("Secret line"),
        )
        for (printed in listOf(notice.toString(), PostPlan.of(notice).toString())) {
            assertTrue(printed, printed.contains("titleBytes=12"))
            assertFalse(printed, printed.contains("Secret"))
        }
        val refusal = RequestRefusal(Fault.TooLong, Field.Title)
        assertEquals("TooLong(Title)", refusal.message)
    }
}
