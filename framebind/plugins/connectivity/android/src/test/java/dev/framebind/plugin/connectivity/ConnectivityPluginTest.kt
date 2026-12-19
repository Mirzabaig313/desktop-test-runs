package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The plugin's calls, events and listening on a [FakeNetworkSource]. */
class ConnectivityPluginTest {
    private val wifi = ConnectivityState(online = true, metered = false, kind = 1)
    private val cellular = ConnectivityState(online = true, metered = true, kind = 2)
    private val portal = ConnectivityState(online = false, metered = false, kind = 1)

    private val source = FakeNetworkSource(wifi)
    private val plugin = ConnectivityPlugin { source }
    private val host = TestPluginHost()

    private fun call(method: Int, payload: ByteArray = ByteArray(0)): PluginAnswer? {
        var answer: PluginAnswer? = null
        val call = PluginTesting.forTest(plugin, 1, method, payload) { answer = it }
        PluginTesting.runOnCall(plugin, call)
        return answer
    }

    private fun emitted(): List<ByteArray> = host.events.map {
        assertEquals(ConnectivityModel.EVENT_CHANGED, it.event)
        it.payload
    }

    @Test
    fun theConstantsMatchTheCrateMetadata() {
        assertEquals("framebind.connectivity", ConnectivityPlugin.CHANNEL)
        assertEquals(64, ConnectivityPlugin.MAX_MESSAGE_BYTES)
        assertFalse(ConnectivityPlugin.SENSITIVE)
        assertEquals(ConnectivityPlugin.CHANNEL, plugin.channel)
        assertEquals(ConnectivityPlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(ConnectivityPlugin.SENSITIVE, plugin.sensitive)
        assertTrue(plugin.runsOnMain)
    }

    @Test
    fun stateAnswersTheCurrentNetworkWithoutListening() {
        plugin.onAttach(host)
        assertEquals(PluginAnswer.Reply(byteArrayOf(1, 0, 1)), call(ConnectivityModel.STATE))
        source.state = ConnectivityModel.NO_NETWORK
        assertEquals(PluginAnswer.Reply(byteArrayOf(0, 0, 0)), call(ConnectivityModel.STATE))
        assertEquals(0, source.registers)
    }

    @Test
    fun aStateWithAPayloadIsABadMessage() {
        plugin.onAttach(host)
        assertEquals(PluginAnswer.BadMessage, call(ConnectivityModel.STATE, byteArrayOf(0)))
        assertEquals(0, source.reads)
    }

    @Test
    fun anUnknownMethodIsRefused() {
        plugin.onAttach(host)
        assertEquals(PluginAnswer.UnknownMethod, call(2))
    }

    @Test
    fun aCallBeforeAttachIsAnError() {
        assertTrue(call(ConnectivityModel.STATE) is PluginAnswer.Error)
    }

    @Test
    fun emitsOnlyOnChange() {
        plugin.onAttach(host)
        host.listen(plugin)
        source.push(wifi)
        source.push(wifi)
        source.push(cellular)
        source.push(cellular)
        source.push(portal)
        source.push(ConnectivityModel.NO_NETWORK)
        source.push(ConnectivityModel.NO_NETWORK)
        val events = emitted()
        assertEquals(4, events.size)
        assertArrayEquals(byteArrayOf(1, 0, 1), events[0])
        assertArrayEquals(byteArrayOf(1, 1, 2), events[1])
        assertArrayEquals(byteArrayOf(0, 0, 1), events[2])
        assertArrayEquals(byteArrayOf(0, 0, 0), events[3])
    }

    @Test
    fun aNewListenerGetsTheFirstReportAgain() {
        plugin.onAttach(host)
        host.listen(plugin)
        source.push(wifi)
        host.unlisten(plugin)
        host.listen(plugin)
        source.push(wifi)
        assertEquals(2, emitted().size)
    }

    @Test
    fun unregistersOnUnlistenAndDetach() {
        plugin.onAttach(host)
        host.listen(plugin)
        assertEquals(1, source.registers)
        host.unlisten(plugin)
        assertEquals(1, source.unregisters)
        // A callback Android queued before the unregister emits nothing.
        source.push(cellular)
        assertEquals(0, host.events.size)

        host.listen(plugin)
        assertEquals(2, source.registers)
        plugin.onDetach()
        assertEquals(2, source.unregisters)
        source.push(portal)
        assertEquals(0, host.events.size)
        // Nothing is registered now: a late unlisten unregisters nothing twice.
        plugin.onUnlisten()
        assertEquals(2, source.unregisters)
    }

    @Test
    fun aDetachWithoutListeningUnregistersNothing() {
        plugin.onAttach(host)
        plugin.onDetach()
        assertEquals(0, source.unregisters)
    }
}
