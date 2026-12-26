package dev.framebind.host.plugin

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * One call's claim and wipe, through the `internal` constructor with a recording sink. These
 * carry the wipe assertions: a bridge test cannot reach the payload of a call whose onCall never
 * ran. Each wipe path asserts the bytes and that the payload was zero-filled exactly once.
 */
class PluginCallTest {
    private val sent = LinkedBlockingQueue<Long>()
    private val sink = ReplySink { id, _, _, _, _ -> sent += id }

    private fun secret() = byteArrayOf(1, 2, 3, 4)

    /** A sensitive call; [background] picks the background rule (payload wiped on the answer). */
    private fun call(background: Boolean = true) =
        PluginCall(
            7, 0, secret(), sensitive = true, channel = "framebind.t",
            wipePayloadOnAnswer = background, sink = sink,
        )

    @Test
    fun aSensitiveCallPrintsNoLengthAndAPlainOnePrintsIts() {
        assertFalse("a sensitive call's length is printed", "len" in call().toString())
        val plain = PluginCall(
            8, 0, secret(), sensitive = false, channel = "framebind.t",
            wipePayloadOnAnswer = true, sink = sink,
        )
        assertTrue("a plain call's length is not printed", "len=4" in plain.toString())
    }

    @Test
    fun abandonBeforeTheStartRefusesTheStartAndWipes() {
        val c = call()
        c.abandon()
        assertFalse("onCall may run after the cancel", c.beginOnCall())
        assertTrue(isZeroFilled(c.payload))
        assertEquals(1, c.payloadWipes)
    }

    @Test
    fun abandonWhileRunningKeepsThePayloadUntilOnCallReturns() {
        for (background in listOf(true, false)) {
            val c = call(background)
            assertTrue(c.beginOnCall())
            c.abandon()
            assertArrayEquals("wiped under a running onCall", secret(), c.payload)
            assertEquals(0, c.payloadWipes)
            c.onCallReturned()
            assertTrue(isZeroFilled(c.payload))
            assertEquals(1, c.payloadWipes)
        }
    }

    @Test
    fun abandonAfterOnCallReturnedWipesAtOnce() {
        val c = call(background = true)
        assertTrue(c.beginOnCall())
        c.onCallReturned()
        // A background call's payload waits for its answer; none came.
        assertArrayEquals(secret(), c.payload)
        c.abandon()
        assertTrue(isZeroFilled(c.payload))
        assertEquals(1, c.payloadWipes)
    }

    @Test
    fun aReplyAfterAbandonIsNotSentAndIsWiped() {
        val c = call()
        assertTrue(c.beginOnCall())
        c.abandon()
        val reply = byteArrayOf(9, 9)
        c.reply(reply)
        c.error(1, "late")
        assertTrue("a cancelled call's reply was sent", sent.isEmpty())
        assertTrue(isZeroFilled(reply))
        assertEquals("an ignored answer wiped the payload under onCall", 0, c.payloadWipes)
        c.onCallReturned()
        assertEquals(1, c.payloadWipes)
    }

    @Test
    fun isCancelledFollowsAbandon() {
        val c = call()
        assertFalse(c.isCancelled)
        c.abandon()
        assertTrue(c.isCancelled)
        val answered = call()
        assertTrue(answered.beginOnCall())
        answered.reply()
        answered.onCallReturned()
        assertFalse(answered.isCancelled)
    }

    @Test
    fun anAnsweredBackgroundCallIsWipedOnceOnItsAnswer() {
        val c = call(background = true)
        assertTrue(c.beginOnCall())
        c.reply()
        assertEquals(listOf(7L), sent.toList())
        assertTrue(isZeroFilled(c.payload))
        assertEquals(1, c.payloadWipes)
        c.onCallReturned()
        // Shutdown abandons what is still pending; an answered call is wiped no more.
        c.abandon()
        assertEquals(1, c.payloadWipes)
    }

    @Test
    fun aBackgroundCallAnsweredWithoutAReplyIsWipedOnItsAnswer() {
        val answers = mapOf<String, (PluginCall) -> Unit>(
            "error" to { it.error(1, "failed") },
            "unknownMethod" to { it.unknownMethod() },
            "badMessage" to { it.badMessage() },
        )
        for ((name, answer) in answers) {
            val c = call(background = true)
            assertTrue(c.beginOnCall())
            assertArrayEquals("$name: wiped before the answer", secret(), c.payload)
            answer(c)
            assertTrue("$name: the payload was not wiped", isZeroFilled(c.payload))
            assertEquals(name, 1, c.payloadWipes)
        }
        assertEquals(listOf(7L, 7L, 7L), sent.toList())
    }

    @Test
    fun anAnsweredMainThreadCallIsWipedOnceWhenOnCallReturns() {
        val c = call(background = false)
        assertTrue(c.beginOnCall())
        c.reply()
        assertArrayEquals(
            "the main-thread rule keeps the payload until onCall returns",
            secret(),
            c.payload,
        )
        c.onCallReturned()
        assertTrue(isZeroFilled(c.payload))
        c.abandon()
        assertEquals(1, c.payloadWipes)
        assertEquals(listOf(7L), sent.toList())
    }

    @Test
    fun aCallDroppedAtShutdownBeforeItStartedIsWipedOnce() {
        val c = call()
        // Shutdown's sweep, then runCall's own `shut` path: both abandon.
        c.abandon()
        c.abandon()
        assertFalse(c.beginOnCall())
        assertTrue(isZeroFilled(c.payload))
        assertEquals(1, c.payloadWipes)
        assertTrue(sent.isEmpty())
    }

    @Test(timeout = 60_000)
    fun aCancelRacingTheStartEitherRefusesTheStartOrWaitsForTheReturn() {
        // The path taken varies with the scheduling; the asserted property does not.
        repeat(500) {
            val c = call()
            val barrier = CyclicBarrier(2)
            val wipedUnderOnCall = AtomicBoolean(false)
            val started = AtomicBoolean(false)
            val worker = Thread {
                barrier.await(5, TimeUnit.SECONDS)
                if (c.beginOnCall()) {
                    started.set(true)
                    // onCall reads the payload; a cancel must not have zeroed it.
                    if (!c.payload.contentEquals(secret())) wipedUnderOnCall.set(true)
                    c.onCallReturned()
                }
            }
            worker.start()
            barrier.await(5, TimeUnit.SECONDS)
            c.abandon()
            worker.join(5_000)
            assertFalse(worker.isAlive)
            assertFalse("a payload was wiped under a running onCall", wipedUnderOnCall.get())
            assertTrue(isZeroFilled(c.payload))
            assertEquals(1, c.payloadWipes)
            assertTrue(sent.isEmpty())
            // Whichever won, a later start is refused.
            assertFalse(c.beginOnCall())
            if (started.get()) assertTrue(c.isCancelled)
        }
    }
}
