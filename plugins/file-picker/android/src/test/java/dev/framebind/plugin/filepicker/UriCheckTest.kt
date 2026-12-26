package dev.framebind.plugin.filepicker

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The picked URI is checked before anything is opened: a scheme other than `content`, no
 * authority, an authority that resolves to no provider, or one of a provider of the app's own
 * uid answers code 2, and the document is never opened. Every failure's message is fixed.
 */
class UriCheckTest {
    /** Picks with [document] and returns the answer's code; asserts nothing was opened. */
    private fun refusedCode(document: FakeDocument, source: FakeSource): Int {
        val h = Harness(source)
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        h.awaitReadEnd()
        val answer = pending.answer()
        assertEquals("never opened", 0, document.newReads.get())
        return codeOf(answer)
    }

    @Test
    fun aFileSchemeIsRefused() {
        for (scheme in listOf("file", "android.resource", "http", "CONTENT", null)) {
            val document = FakeDocument(scheme = scheme)
            val source = FakeSource(document)
            assertEquals("$scheme", 2, refusedCode(document, source))
            assertEquals("no provider looked up", 0, source.uidAsked.get())
        }
    }

    @Test
    fun theAppsOwnAuthorityIsRefused() {
        val own = "dev.app.files"
        val document = FakeDocument(authority = own)
        val source = FakeSource(document, uids = mapOf(own to APP_UID))
        assertEquals(2, refusedCode(document, source))
        assertEquals(1, source.uidAsked.get())
    }

    @Test
    fun anUnresolvedAuthorityIsRefused() {
        val document = FakeDocument(authority = "com.example.unknown")
        assertEquals(2, refusedCode(document, FakeSource(document)))
    }

    @Test
    fun noAuthorityIsRefused() {
        val document = FakeDocument(authority = null)
        val source = FakeSource(document)
        assertEquals(2, refusedCode(document, source))
        assertEquals(0, source.uidAsked.get())
    }

    @Test
    fun aResultWithNoUriIsUnreadable() {
        val h = Harness(FakeSource(document = null))
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        assertEquals(2, codeOf(pending.answer()))
        // The slot is free again.
        h.pick(id = 2)
        h.picker()
    }

    @Test
    fun aResultWithNoDataIsUnreadable() {
        val h = Harness(FakeSource())
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, null)
        assertEquals(2, codeOf(pending.answer()))
    }

    @Test
    fun aForeignProviderIsOpened() {
        val read = FakeRead("ok".toByteArray())
        val h = Harness(FakeSource(FakeDocument(read = read)))
        pickedOf(h.pickAndRead())
        assertTrue(read.closes.get() >= 1)
    }

    @Test
    fun anOpenFailureAnswersAFixedMessage() {
        val secret = "/storage/emulated/0/secret-name.pdf"
        val failures = listOf(
            SecurityException(secret),
            java.io.FileNotFoundException(secret),
            IllegalArgumentException(secret),
            IllegalStateException(secret),
        )
        for (failure in failures) {
            val read = FakeRead(10, FilledStream(10), openFails = failure)
            val h = Harness(FakeSource(FakeDocument(read = read)))
            val answer = h.pickAndRead()
            assertEquals(2, codeOf(answer))
            val message = (answer as dev.framebind.host.plugin.PluginAnswer.Error).message
            assertEquals(FilePickerErrorCode.UNREADABLE.message, message)
            assertFalse(message.contains("secret"))
            assertEquals("closed after a failed open", 1, read.closes.get())
            assertEquals(0, read.streamReads)
        }
    }
}
