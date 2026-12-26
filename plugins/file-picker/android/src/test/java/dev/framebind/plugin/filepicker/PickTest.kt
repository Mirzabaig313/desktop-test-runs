package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A PICK starts the system's document picker with the request's types, answers a closed picker
 * with the `closed` reply, refuses a bad request before any picker, and runs one pick at a time:
 * a second pick while one runs answers code 4, also after the first was cancelled while its
 * picker is still on screen.
 */
class PickTest {
    @Test
    fun pickStartsOpenDocumentWithTheTypes() {
        val one = Harness(FakeSource())
        one.pick(listOf("image/png"))
        val picker = one.picker()
        val request = one.source.requests.single()
        assertEquals("android.intent.action.OPEN_DOCUMENT", request.action)
        assertEquals("android.intent.category.OPENABLE", request.category)
        assertEquals("image/png", request.type)
        assertNull(request.mimeTypes)
        assertSame(one.source.lastIntent, picker.intent)

        val none = Harness(FakeSource())
        none.pick()
        none.picker()
        assertEquals("*/*", none.source.requests.single().type)
        assertNull(none.source.requests.single().mimeTypes)

        val two = Harness(FakeSource())
        two.pick(listOf("image/*", "application/pdf"))
        two.picker()
        val both = two.source.requests.single()
        assertEquals("*/*", both.type)
        assertEquals(listOf("image/*", "application/pdf"), both.mimeTypes)
    }

    @Test
    fun aClosedPickerRepliesClosed() {
        val h = Harness(FakeSource())
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_CANCELED, null)
        assertEquals(PluginAnswer.Reply(byteArrayOf(1, 0)), pending.answer())
        // The slot is free again: the next pick starts a picker.
        h.pick(id = 2)
        h.picker()
    }

    @Test
    fun aSecondPickIsBusy() {
        val document = FakeDocument(read = FakeRead("hi".toByteArray()))
        val h = Harness(FakeSource(document))
        val first = h.pick(id = 1)
        val picker = h.picker()

        assertEquals(4, codeOf(h.pick(id = 2).answer()))
        assertFalse("no second picker", h.pickerStarted())

        // Rust gave up on the first pick, but its picker is still on screen: still busy.
        PluginTesting.cancelForTest(first.call)
        h.plugin.onCancel(first.call.id)
        assertEquals(4, codeOf(h.pick(id = 3).answer()))
        assertFalse("no third picker", h.pickerStarted())

        // The picker returns for the cancelled pick: the file is never opened, the slot frees.
        picker.answer(Harness.RESULT_OK, Intent())
        assertEquals(0, document.newReads.get())
        assertTrue(first.answers.isEmpty())
        val fourth = h.pick(id = 4)
        h.picker().answer(Harness.RESULT_OK, Intent())
        h.awaitReadEnd()
        assertArrayEquals("hi".toByteArray(), pickedOf(fourth.answer()).data)

        // A pick after a reply is never busy: the slot is freed before the answer goes.
        h.pick(id = 5)
        h.picker()
    }

    @Test
    fun aBadTypeIsRefusedBeforeThePicker() {
        val cases = listOf(
            listOf("Image/png"),
            listOf("image/png; charset=x"),
            listOf("*/png"),
            listOf(""),
            List(FilePickerPlugin.MAX_TYPES + 1) { "text/plain" },
            listOf("application/" + "a".repeat(FilePickerPlugin.MAX_TYPE_BYTES - 11)),
        )
        for (types in cases) {
            val h = Harness(FakeSource())
            assertEquals("$types", 3, codeOf(h.pick(types).answer()))
            assertFalse(h.pickerStarted())
        }
        // At the limits it starts.
        val h = Harness(FakeSource())
        h.pick(listOf("application/" + "a".repeat(FilePickerPlugin.MAX_TYPE_BYTES - 12)))
        h.picker()
        val many = Harness(FakeSource())
        many.pick(List(FilePickerPlugin.MAX_TYPES) { "text/plain" })
        many.picker()
    }

    @Test
    fun aMalformedRequestIsABadMessage() {
        val cases = listOf(
            ByteArray(0),
            byteArrayOf(1),
            requestOf(emptyList(), version = 2),
            requestOf(listOf("text/plain")) + byteArrayOf(0),
            requestOf(listOf("text/plain")).copyOf(8),
        )
        for (payload in cases) {
            val h = Harness(FakeSource())
            assertEquals(PluginAnswer.BadMessage, h.call(payload).answer())
            assertFalse(h.pickerStarted())
        }
    }

    @Test
    fun anUnknownMethodIsRefused() {
        val h = Harness(FakeSource())
        val answer = h.call(requestOf(emptyList()), method = 1).answer()
        assertEquals(PluginAnswer.UnknownMethod, answer)
        assertFalse(h.pickerStarted())
    }

    @Test
    fun theChannelIsTheRustHalfs() {
        val plugin = FilePickerPlugin()
        assertEquals("framebind.file_picker", plugin.channel)
        assertEquals(33_619_968, plugin.maxMessage)
        assertTrue(plugin.sensitive)
        assertFalse(plugin.runsOnMain)
        assertEquals(1, plugin.concurrency)
        assertEquals(FilePickerPlugin.CHANNEL, plugin.channel)
        assertEquals(FilePickerPlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(FilePickerPlugin.SENSITIVE, plugin.sensitive)
        assertEquals(33_554_432, FilePickerPlugin.MAX_PICKED_FILE_BYTES)
        assertEquals(1_024, FilePickerPlugin.MAX_FILE_NAME_BYTES)
        assertEquals(127, FilePickerPlugin.MAX_TYPE_BYTES)
        assertEquals(8, FilePickerPlugin.MAX_TYPES)
        assertEquals(0, FilePickerPlugin.PICK)
        assertEquals(
            listOf(1, 2, 3, 4, 5),
            listOf(
                FilePickerErrorCode.TOO_LARGE, FilePickerErrorCode.UNREADABLE,
                FilePickerErrorCode.BAD_TYPE, FilePickerErrorCode.BUSY,
                FilePickerErrorCode.CANCELLED,
            ).map { it.code },
        )
    }
}
