package dev.framebind.host.plugin

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** [TestPluginHost], through its public names only, as a plugin module outside `:host` sees it. */
class TestPluginHostTest {
    /** Records its listen hooks, so a test can see the host's state when they ran. */
    private class ListeningPlugin(private val host: TestPluginHost) : Plugin {
        override val channel = "framebind.testing"
        override val sensitive = false
        val seen = LinkedBlockingQueue<String>()
        override fun onCall(call: PluginCall) = call.unknownMethod()
        override fun onListen() {
            seen += "listen:${host.isListening}"
        }
        override fun onUnlisten() {
            seen += "unlisten:${host.isListening}"
        }
    }

    @Test
    fun emitIsRecordedAndItsArrayWiped() {
        val host = TestPluginHost()
        val bytes = byteArrayOf(3, 1, 4)
        host.emit(2, bytes)
        val event = host.events.single()
        assertEquals(2, event.event)
        assertArrayEquals(byteArrayOf(3, 1, 4), event.payload)
        assertTrue(isZeroFilled(bytes))
    }

    @Test
    fun eachEmitRecordsWhetherRustWasListening() {
        val host = TestPluginHost()
        val plugin = ListeningPlugin(host)
        assertFalse(host.emit(1, byteArrayOf(1)))
        host.listen(plugin)
        assertTrue(host.emit(2, byteArrayOf(2)))
        host.unlisten(plugin)
        assertFalse(host.emit(3, byteArrayOf(3)))
        assertEquals(
            listOf(1 to false, 2 to true, 3 to false),
            host.events.map { it.event to it.whileListening },
        )
        // As on the bridge, the state changes before the hook runs.
        assertEquals(listOf("listen:true", "unlisten:false"), plugin.seen.toList())
    }

    @Test
    fun aPermissionRequestIsRecordedAndAnswered() {
        val host = TestPluginHost()
        val results = LinkedBlockingQueue<Boolean>()
        host.requestPermission("android.permission.CAMERA") { results += it }
        val request = host.permissionRequests.single()
        assertEquals("android.permission.CAMERA", request.permission)
        assertTrue("the result ran before the test answered", results.isEmpty())
        request.answer(true)
        request.answer(false)
        assertEquals(listOf(true), results.toList())
    }

    @Test
    fun aScheduledBlockRunsOnlyWhenTheTestSaysSo() {
        val host = TestPluginHost()
        val ran = LinkedBlockingQueue<String>()
        host.schedule(500) { ran += "late" }
        host.schedule(100) { ran += "early" }
        val dropped = host.schedule(50) { ran += "dropped" }
        host.schedule(10) { throw IllegalStateException("ignored, as the bridge ignores it") }
        assertTrue(dropped.cancel(false))
        assertEquals(listOf(10L, 100L, 500L), host.scheduledDelays)
        assertTrue("a block ran on its own", ran.isEmpty())
        assertEquals(3, host.runScheduled())
        assertEquals(listOf("early", "late"), ran.toList())
        assertEquals(emptyList<Long>(), host.scheduledDelays)
        assertEquals(0, host.runScheduled())
    }

    @Test
    fun scheduleThrowsPastItsLimitAsTheBridgeDoes() {
        val host = TestPluginHost(scheduleLimit = 2)
        val first = host.schedule(10) {}
        host.schedule(20) {}
        try {
            host.schedule(30) {}
            fail("a block past the limit was taken")
        } catch (e: RejectedExecutionException) {
            // The bridge throws the same type past MAX_SCHEDULED_BLOCKS.
        }
        assertEquals("the waiting blocks were kept", listOf(10L, 20L), host.scheduledDelays)
        // A cancelled block no longer waits, so it frees its place.
        assertTrue(first.cancel(false))
        host.schedule(30) {}
        assertEquals(listOf(20L, 30L), host.scheduledDelays)
        // Run blocks no longer wait either.
        assertEquals(2, host.runScheduled())
        host.schedule(40) {}
        host.schedule(50) {}
        assertEquals(listOf(40L, 50L), host.scheduledDelays)
    }

    @Test
    fun theDefaultScheduleLimitIsTheBridges() {
        val host = TestPluginHost()
        repeat(1_024) { host.schedule(1) {} }
        try {
            host.schedule(1) {}
            fail("a block past 1,024 waiting was taken")
        } catch (e: RejectedExecutionException) {
            // As the bridge's MAX_SCHEDULED_BLOCKS.
        }
    }

    @Test
    fun blocksOfEqualDelayRunInSchedulingOrder() {
        val host = TestPluginHost()
        val ran = LinkedBlockingQueue<Int>()
        for (i in 1..5) host.schedule(100) { ran += i }
        host.runScheduled()
        assertEquals(listOf(1, 2, 3, 4, 5), ran.toList())
    }

    @Test
    fun aBlockThatCancelsAnotherDueBlockIsNotAnError() {
        val host = TestPluginHost()
        val ran = LinkedBlockingQueue<String>()
        var second: Future<*>? = null
        host.schedule(10) {
            ran += "first"
            second?.cancel(false)
        }
        second = host.schedule(20) { ran += "second" }
        assertEquals(1, host.runScheduled())
        assertEquals(listOf("first"), ran.toList())
    }

    @Test
    fun theActivityIsNotAvailable() {
        val host = TestPluginHost()
        val thrown = try {
            host.activity
            null
        } catch (e: UnsupportedOperationException) {
            e
        }
        assertTrue(thrown != null)
    }

    @Test
    fun anEventsToStringShowsItsLengthOnly() {
        val host = TestPluginHost()
        host.emit(1, byteArrayOf(77, 77, 77))
        val text = host.events.single().toString()
        assertFalse("bytes printed: $text", text.contains("77"))
        assertTrue("no length: $text", text.contains("len=3"))
    }

    @Test
    fun aCheckAnswersTheScriptedState() {
        val host = TestPluginHost()
        assertEquals(PermissionState.DENIED, host.permissionState(CAMERA))
        host.setPermissionState(CAMERA, PermissionState.GRANTED)
        assertEquals(PermissionState.GRANTED, host.permissionState(CAMERA))
        val refused = try {
            host.setPermissionState(CAMERA, PermissionState.BLOCKED)
            null
        } catch (e: IllegalArgumentException) {
            e
        }
        assertTrue("a check is never scripted BLOCKED", refused != null)
        assertEquals(PermissionState.GRANTED, host.permissionState(CAMERA))
    }

    @Test
    fun aStateRequestWaitsForTheTestsAnswer() {
        val host = TestPluginHost()
        val states = LinkedBlockingQueue<Int>()
        host.requestPermissionState(CAMERA) { states += it }
        val request = host.permissionStateRequests.single()
        assertEquals(CAMERA, request.permission)
        assertTrue("the result ran before the test answered", states.isEmpty())
        val refused = try {
            request.answer(0)
            null
        } catch (e: IllegalArgumentException) {
            e
        }
        assertTrue("0 names no state", refused != null)
        request.answer(PermissionState.BLOCKED)
        request.answer(PermissionState.GRANTED)
        assertEquals(listOf(PermissionState.BLOCKED), states.toList())
    }

    private companion object {
        const val CAMERA = "android.permission.CAMERA"
    }
}
