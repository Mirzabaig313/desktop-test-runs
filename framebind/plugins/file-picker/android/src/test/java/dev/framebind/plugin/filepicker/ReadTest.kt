package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import dev.framebind.host.plugin.TestPluginHost
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The read of a picked document: on the plugin's own `framebind-file-picker` thread, the size
 * the provider reports checked against the cap before any read, the stream read capped whatever
 * size was reported, a cancel that closes the descriptor, the name cut at a character boundary
 * within its cap, and the type lower-cased or replaced by `application/octet-stream`.
 */
class ReadTest {
    private val cap = FilePickerPlugin.MAX_PICKED_FILE_BYTES

    @Test
    fun aSizePastTheCapIsRefusedBeforeReading() {
        val read = FakeRead(cap + 1L, FilledStream(cap + 1L))
        val h = Harness(FakeSource(FakeDocument(read = read)))
        assertEquals(1, codeOf(h.pickAndRead()))
        assertEquals("nothing read", 0, read.streamReads)
        assertTrue("nothing allocated", h.allocated.isEmpty())
        assertEquals(1, read.closes.get())
    }

    @Test
    fun aStreamPastTheCapIsRefused() {
        // Unknown size, and a size that lies low: the cap holds on the bytes read.
        for (reported in listOf(-1L, 10L)) {
            val read = FakeRead(reported, FilledStream(cap + 1L))
            val h = Harness(FakeSource(FakeDocument(read = read)))
            assertEquals("$reported", 1, codeOf(h.pickAndRead()))
            assertTrue(h.allocated.all(::isZeroFilled))
        }
    }

    @Test
    fun aStreamAtTheCapIsRead() {
        val read = FakeRead(-1L, FilledStream(cap.toLong()))
        val h = Harness(FakeSource(FakeDocument(read = read)))
        val picked = pickedOf(h.pickAndRead())
        assertEquals(cap, picked.data.size)
    }

    @Test
    fun aSizeThatLiesHighGivesTheBytesRead() {
        val read = FakeRead(5_000, ByteArrayInputStream("abc".toByteArray()))
        val h = Harness(FakeSource(FakeDocument(read = read)))
        assertArrayEquals("abc".toByteArray(), pickedOf(h.pickAndRead()).data)
    }

    @Test
    fun theReadRunsOffTheMainThread() {
        val read = FakeRead("x".toByteArray())
        val source = FakeSource(FakeDocument(read = read))
        val h = Harness(source)
        pickedOf(h.pickAndRead())
        val main = Thread.currentThread().name
        for (thread in listOf(read.openThread, read.nameThread, read.streamThread)) {
            assertEquals("framebind-file-picker", thread)
            assertNotEquals(main, thread)
        }
        assertEquals("framebind-file-picker", source.uidThread)
    }

    @Test
    fun cancelClosesTheDescriptor() {
        val stream = BlockingStream()
        val read = FakeRead(-1, stream)
        val h = Harness(FakeSource(FakeDocument(read = read)))
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        assertTrue(stream.started.await(WAIT_S, TimeUnit.SECONDS))

        PluginTesting.cancelForTest(pending.call)
        h.plugin.onCancel(pending.call.id)
        assertTrue(read.closed.await(WAIT_S, TimeUnit.SECONDS))
        assertEquals(1, read.cancels.get())
        h.awaitReadEnd()
        assertTrue("a cancelled call gets no answer", pending.answers.isEmpty())
        assertTrue(h.allocated.all(::isZeroFilled))

        // The slot is free once the read ended.
        h.pick(id = 2)
        h.picker()
    }

    @Test
    fun aPickWhileACancelledReadBlocksIsBusy() {
        // A provider whose read ignores the close: the cancelled read keeps the thread.
        val release = CountDownLatch(1)
        val started = CountDownLatch(1)
        val stuck = object : InputStream() {
            override fun read(): Int = block()
            override fun read(b: ByteArray, off: Int, len: Int): Int = block()
            private fun block(): Int {
                started.countDown()
                release.await(WAIT_S, TimeUnit.SECONDS)
                throw IOException("released")
            }
        }
        val h = Harness(FakeSource(FakeDocument(read = FakeRead(-1, stuck))))
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        assertTrue(started.await(WAIT_S, TimeUnit.SECONDS))
        PluginTesting.cancelForTest(pending.call)
        h.plugin.onCancel(pending.call.id)

        assertEquals(4, codeOf(h.pick(id = 2).answer()))

        release.countDown()
        h.awaitReadEnd()
        h.pick(id = 3)
        h.picker()
    }

    @Test
    fun aCancelOfAnotherCallChangesNothing() {
        val h = Harness(FakeSource(FakeDocument(read = FakeRead("ok".toByteArray()))))
        val pending = h.pick(id = 7)
        h.plugin.onCancel(8)
        h.picker().answer(Harness.RESULT_OK, Intent())
        h.awaitReadEnd()
        assertArrayEquals("ok".toByteArray(), pickedOf(pending.answer()).data)
    }

    @Test
    fun detachCancelsTheRead() {
        val stream = BlockingStream()
        val read = FakeRead(-1, stream)
        val h = Harness(FakeSource(FakeDocument(read = read)))
        h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        assertTrue(stream.started.await(WAIT_S, TimeUnit.SECONDS))
        h.plugin.onDetach()
        assertTrue(read.closed.await(WAIT_S, TimeUnit.SECONDS))
        assertEquals(1, read.cancels.get())
    }

    @Test
    fun aSecondAttachReadsAgain() {
        val source = FakeSource(FakeDocument(read = FakeRead("ok".toByteArray())))
        val plugin = FilePickerPlugin({ source }, ::newReader, ::ByteArray, cap)
        plugin.onAttach(TestPluginHost(sensitive = true))
        plugin.onDetach()
        // A later activity lists the same plugin object: its read thread is a new one.
        val host = TestPluginHost(sensitive = true)
        plugin.onAttach(host)
        val answers = LinkedBlockingQueue<PluginAnswer>()
        val payload = requestOf(emptyList())
        val call = PluginTesting.forTest(plugin, 1, FilePickerPlugin.PICK, payload) {
            answers += it
        }
        PluginTesting.runOnCall(plugin, call)
        val picker = checkNotNull(host.activityResultRequests.poll(WAIT_S, TimeUnit.SECONDS))
        picker.answer(Harness.RESULT_OK, Intent())
        val answer = checkNotNull(answers.poll(WAIT_S, TimeUnit.SECONDS)) { "no answer" }
        assertArrayEquals("ok".toByteArray(), pickedOf(answer).data)
        plugin.onDetach()
    }

    @Test
    fun aFailedReadIsUnreadable() {
        val failing = object : InputStream() {
            var left = 3
            override fun read(): Int = if (left-- > 0) 0x41 else throw IOException("/secret")
        }
        val read = FakeRead(-1, failing)
        val h = Harness(FakeSource(FakeDocument(read = read)))
        assertEquals(2, codeOf(h.pickAndRead()))
        assertEquals(1, read.closes.get())
    }

    @Test
    fun aLongNameIsCutAtACharacter() {
        val max = FilePickerPlugin.MAX_FILE_NAME_BYTES
        val cases = listOf(
            // Two bytes over the boundary: the whole character goes.
            "a".repeat(max - 1) + "é" to "a".repeat(max - 1),
            // A four-byte character (a surrogate pair) that ends past the cap.
            "a".repeat(max - 3) + "😀" to "a".repeat(max - 3),
            // One that ends exactly at the cap is kept.
            "a".repeat(max - 4) + "😀" to "a".repeat(max - 4) + "😀",
            "b".repeat(max) to "b".repeat(max),
            "c".repeat(max + 500) to "c".repeat(max),
            // A lone surrogate is not UTF-8: it is written as U+FFFD.
            "x\uD800y" to "x\uFFFDy",
            "" to "",
        )
        for ((given, sent) in cases) {
            val read = FakeRead("1".toByteArray(), name = given)
            val h = Harness(FakeSource(FakeDocument(read = read)))
            val name = pickedOf(h.pickAndRead()).name
            assertEquals(sent, name)
            assertTrue(name.toByteArray(Charsets.UTF_8).size <= max)
        }
        // No name from the provider is an empty name.
        val read = FakeRead("1".toByteArray(), name = null)
        assertEquals("", pickedOf(Harness(FakeSource(FakeDocument(read = read)))
            .pickAndRead()).name)
    }

    @Test
    fun aTypeOutsideTheGrammarIsOctetStream() {
        val octet = "application/octet-stream"
        val cases = listOf(
            "image/png" to "image/png",
            "Image/PNG" to "image/png",
            "application/vnd.ms-excel" to "application/vnd.ms-excel",
            "text/plain; charset=utf-8" to octet,
            "image/*" to octet,
            "*/*" to octet,
            "image" to octet,
            "" to octet,
            "image/pñg" to octet,
            "a/b/c" to octet,
            "application/" + "a".repeat(115) to "application/" + "a".repeat(115),
            "application/" + "a".repeat(116) to octet,
            null to octet,
        )
        for ((given, sent) in cases) {
            val read = FakeRead("1".toByteArray(), type = given)
            val h = Harness(FakeSource(FakeDocument(read = read)))
            assertEquals("$given", sent, pickedOf(h.pickAndRead()).type)
        }
    }
}
