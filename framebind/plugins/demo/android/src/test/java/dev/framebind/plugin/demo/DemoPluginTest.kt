package dev.framebind.plugin.demo

import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [DemoPlugin]'s calls that post nothing, through `:host`'s test fixtures, on the plugin as an
 * app makes it (on the main looper, which is never reached here). A slow call with a valid
 * duration (method 3), its cancel and the tick are in [DemoPluginPostingTest]. Device info
 * (method 1) with the device's strings reads the host's activity and its package manager, and
 * `TestPluginHost` has no activity: it is checked on a device.
 */
class DemoPluginTest {
    private val answers = LinkedBlockingQueue<PluginAnswer>()
    private val host = TestPluginHost()
    private val plugin = DemoPlugin().apply { onAttach(host) }

    /** A posting that does nothing: the default one reaches the main looper in onDetach. */
    private val idle = object : DemoPlugin.Posting {
        override fun post(delayMs: Long, block: Runnable) {}
        override fun remove(block: Runnable) {}
    }

    /** The plugin on a phone of API level [sdkLevel], attached to [host]. */
    private fun onLevel(sdkLevel: Int) = DemoPlugin(idle, sdkLevel).apply { onAttach(host) }

    private fun callAndAnswers(
        method: Int,
        payload: ByteArray,
        target: DemoPlugin = plugin,
    ): List<PluginAnswer> {
        val call = PluginTesting.forTest(target, 1, method, payload) { answers += it }
        assertTrue(PluginTesting.runOnCall(target, call))
        return answers.toList()
    }

    @Test
    fun theChannelContractIsTheConstantsAndTheRustHalfs() {
        assertEquals("framebind.demo", DemoPlugin.CHANNEL)
        assertEquals(1 shl 20, DemoPlugin.MAX_MESSAGE_BYTES)
        assertEquals(false, DemoPlugin.SENSITIVE)
        assertEquals(DemoPlugin.CHANNEL, plugin.channel)
        assertEquals(DemoPlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(DemoPlugin.SENSITIVE, plugin.sensitive)
    }

    @Test
    fun theFailureMethodIsPluginError7() {
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(7, "demo failure")),
            callAndAnswers(METHOD_FAIL, ByteArray(0)),
        )
    }

    @Test
    fun aSlowCallWithABadPayloadIsABadMessage() {
        assertEquals(
            listOf(PluginAnswer.BadMessage),
            callAndAnswers(METHOD_SLOW, byteArrayOf(1, 2)),
        )
    }

    @Test
    fun aSlowCallOverTenSecondsIsABadMessage() {
        val payload = MessageWriter().u32(10_001).finish()
        assertEquals(listOf(PluginAnswer.BadMessage), callAndAnswers(METHOD_SLOW, payload))
    }

    @Test
    fun anUnknownMethodIsSaidSo() {
        assertEquals(listOf(PluginAnswer.UnknownMethod), callAndAnswers(99, ByteArray(0)))
    }

    @Test
    fun aCancelOfAnUnknownIdIsIgnored() {
        plugin.onCancel(42)
        assertTrue(answers.isEmpty())
    }

    @Test
    fun demoAnswersNotificationAccess() {
        val modern = onLevel(36)
        host.setPermissionState(POST_NOTIFICATIONS, PermissionState.GRANTED)
        val check = MessageWriter().bool(false).finish()
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Reply(byteArrayOf(PermissionState.GRANTED.toByte()))),
            callAndAnswers(METHOD_NOTIFICATIONS_ACCESS, check, modern),
        )
        assertTrue("a check asks nothing", host.permissionStateRequests.isEmpty())

        answers.clear()
        val ask = MessageWriter().bool(true).finish()
        callAndAnswers(METHOD_NOTIFICATIONS_ACCESS, ask, modern)
        val request = host.permissionStateRequests.single()
        assertEquals(POST_NOTIFICATIONS, request.permission)
        assertTrue("answered before the request's answer", answers.isEmpty())
        request.answer(PermissionState.BLOCKED)
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Reply(byteArrayOf(PermissionState.BLOCKED.toByte()))),
            answers.toList(),
        )
    }

    @Test
    fun aBadAccessPayloadIsABadMessage() {
        for (payload in listOf(ByteArray(0), byteArrayOf(2), byteArrayOf(1, 0))) {
            answers.clear()
            assertEquals(
                listOf(PluginAnswer.BadMessage),
                callAndAnswers(METHOD_NOTIFICATIONS_ACCESS, payload),
            )
        }
        assertTrue(host.permissionStateRequests.isEmpty())
    }

    @Test
    fun belowApi33AccessIsGrantedWithoutAsking() {
        // POST_NOTIFICATIONS does not exist there, and notifications post without it.
        host.setPermissionState(POST_NOTIFICATIONS, PermissionState.DENIED)
        val granted = PluginAnswer.Reply(byteArrayOf(PermissionState.GRANTED.toByte()))
        for (ask in listOf(false, true)) {
            answers.clear()
            val payload = MessageWriter().bool(ask).finish()
            assertEquals(
                listOf<PluginAnswer>(granted),
                callAndAnswers(METHOD_NOTIFICATIONS_ACCESS, payload, onLevel(32)),
            )
        }
        assertTrue("nothing asked", host.permissionStateRequests.isEmpty())
    }

    @Test
    fun notificationAccessAfterDetachIsError1Detached() {
        val detached = DemoPlugin(idle, 36).apply {
            onAttach(TestPluginHost())
            onDetach()
        }
        val ask = MessageWriter().bool(true).finish()
        val call = PluginTesting.forTest(detached, 1, METHOD_NOTIFICATIONS_ACCESS, ask) {
            answers += it
        }
        assertTrue(PluginTesting.runOnCall(detached, call))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Error(1, "detached")), answers.toList())
    }

    /**
     * The guide's section "A plugin that needs a permission" quotes [DemoPlugin]'s method 4
     * word for word (its lines one indent in), so the guide shows the code that runs.
     */
    @Test
    fun theGuideQuotesNotificationAccessWordForWord() {
        val head = "From `plugins/demo/android/src/main/java/dev/framebind/plugin/demo/" +
            "DemoPlugin.kt`:\n\n```kotlin\n"
        val guide = findAbove("docs/guides/writing-a-plugin.md").readText()
        val section = guide.indexOf(". A plugin that needs a permission\n")
        assertTrue("the guide's permission section is missing", section >= 0)
        val start = guide.indexOf(head, section)
        assertTrue("the guide's DemoPlugin.kt block is missing", start >= 0)
        val body = guide.substring(start + head.length, guide.indexOf("\n```", start + head.length))
        val indented = body.lines().joinToString("\n") { if (it.isEmpty()) it else "    $it" }
        val source = findAbove(
            "plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt",
        ).readText()
        assertTrue("DemoPlugin.kt does not hold the guide's block", source.contains(indented))
    }

    /** [relative], looked up from the test's working folder and each folder above it. */
    private fun findAbove(relative: String): File {
        val start = File(System.getProperty("user.dir") ?: ".").absoluteFile
        return generateSequence(start) { it.parentFile }
            .map { it.resolve(relative) }
            .firstOrNull { it.isFile }
            ?: error("$relative not found above $start")
    }

    private companion object {
        const val METHOD_FAIL = 2
        const val METHOD_SLOW = 3
        const val METHOD_NOTIFICATIONS_ACCESS = 4
        const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
    }
}
