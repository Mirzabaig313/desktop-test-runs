package dev.framebind.plugin.battery

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Keeps the battery example of the plugin guide compiling. `BatteryPlugin.kt` beside this file is
 * the guide's code block, word for word. The level and the broadcast need a device.
 */
class BatteryPluginGuideTest {
    private val answers = mutableListOf<PluginAnswer>()

    private fun call(plugin: BatteryPlugin, method: Int, payload: ByteArray = ByteArray(0)) {
        val call = PluginTesting.forTest(plugin, 1, method, payload) { answers += it }
        PluginTesting.runOnCall(plugin, call)
    }

    @Test
    fun theGuideQuotesThisFileWordForWord() {
        val head = "`plugins/battery/android/src/main/java/dev/framebind/plugin/battery/" +
            "BatteryPlugin.kt`:\n\n```kotlin\n"
        val guide = findAbove("docs/guides/writing-a-plugin.md").readText()
        val start = guide.indexOf(head)
        assertTrue("the guide's BatteryPlugin.kt block is missing", start >= 0)
        val body = guide.substring(start + head.length, guide.indexOf("\n```", start + head.length))
        val source = findAbove(
            "plugins/demo/android/src/test/java/dev/framebind/plugin/battery/BatteryPlugin.kt",
        ).readText()
        assertEquals(body + "\n", source)
    }

    @Test
    fun theChannelContractIsTheConstants() {
        val plugin = BatteryPlugin()
        assertEquals("com.example.battery", BatteryPlugin.CHANNEL)
        assertEquals(64, BatteryPlugin.MAX_MESSAGE_BYTES)
        assertEquals(false, BatteryPlugin.SENSITIVE)
        assertEquals(BatteryPlugin.CHANNEL, plugin.channel)
        assertEquals(BatteryPlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(BatteryPlugin.SENSITIVE, plugin.sensitive)
    }

    @Test
    fun anUnknownMethodIsAnsweredUnknownMethod() {
        call(BatteryPlugin().apply { onAttach(TestPluginHost()) }, method = 9)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.UnknownMethod), answers)
    }

    @Test
    fun theLevelWithAPayloadIsABadMessage() {
        val plugin = BatteryPlugin().apply { onAttach(TestPluginHost()) }
        call(plugin, method = 1, byteArrayOf(1))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), answers)
    }

    @Test
    fun theLevelAfterDetachIsError1Detached() {
        val plugin = BatteryPlugin().apply {
            onAttach(TestPluginHost())
            onDetach()
        }
        call(plugin, method = 1)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Error(1, "detached")), answers)
    }

    @Test
    fun listeningWhileDetachedEmitsNothing() {
        val host = TestPluginHost()
        val plugin = BatteryPlugin().apply {
            onAttach(host)
            onDetach()
        }
        plugin.onListen()
        plugin.onUnlisten()
        assertTrue(host.events.isEmpty())
    }

    private fun findAbove(relative: String): File {
        val start = File(System.getProperty("user.dir") ?: ".").absoluteFile
        return generateSequence(start) { it.parentFile }
            .map { it.resolve(relative) }
            .firstOrNull { it.isFile }
            ?: error("$relative not found above $start")
    }
}
