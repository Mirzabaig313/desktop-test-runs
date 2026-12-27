package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.io.IOException
import java.security.ProviderException
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout

/**
 * Every array of ours that held a secret is zero-filled once a call is over, however it ended: the
 * payload, the copy that a put's thread works on (which is what the cipher is given), what the
 * cipher gave a get, and the reply made of it, which the host zero-fills when it takes it.
 */
class WipeTest {
    @get:Rule val temporary = TemporaryFolder()

    /** A turn that is never given back hangs the next call: a hang guard for that. */
    @get:Rule val hangGuard: Timeout = Timeout.seconds(3 * HANG_S)

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    private fun assertWiped(what: String, vararg made: Made) {
        for (one in made) assertTrue("$what: the payload", isZeroFilled(one.call.payload))
        assertTrue("$what: a copy", system.copies.all(::isZeroFilled))
        assertTrue("$what: the cipher's", system.ciphers.secrets.all(::isZeroFilled))
        // The host wipes a reply that was handed on right after the test has its answer.
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(HANG_S)
        while (!system.replies.all(::isZeroFilled)) {
            assertTrue("$what: a reply", System.nanoTime() < end)
        }
    }

    private fun check(what: String, request: Request, expected: Any) {
        val made = plugin.make(request)
        assertEquals(what, expected, made.answer())
        assertWiped(what, made)
    }

    @Test
    fun everySecretArrayIsZeroFilled() {
        check("a put", put("token", SECRET), DONE)
        assertEquals(1, system.copies.size)
        assertTrue("the cipher got the copy", system.ciphers.secrets.single() === system.copies[0])
        check("a get", get("token"), found(SECRET))
        assertEquals(2, system.ciphers.secrets.size)
        check("a get of none", get("no"), NOTHING)
    }

    @Test
    fun aFailedPutIsZeroFilled() {
        val failures: Map<String, () -> Unit> = mapOf(
            "the user" to { system.isUserUnlocked = { false } },
            "the lock" to { system.disk.failure = "lock" to IOException() },
            "the key" to { system.keys.makeFailure = ProviderException() },
            "the cipher" to {
                system.ciphers.failure = FakeCiphers.Stage.FINISH to ProviderException()
            },
            "the write" to { system.disk.failure = "write" to IOException() },
            "an error" to { system.keys.findFailure = AssertionError() },
            "no memory" to { system.keys.findFailure = OutOfMemoryError() },
            "no thread" to { system.threadFailure = IllegalStateException() },
        )
        for ((what, fail) in failures) {
            fail()
            val made = plugin.make(put("token", SECRET))
            assertTrue(what, made.answer() != DONE)
            assertWiped(what, made)
            system.isUserUnlocked = { true }
            system.disk.failure = null
            system.keys.makeFailure = null
            system.keys.findFailure = null
            system.ciphers.failure = null
            system.threadFailure = null
        }
        assertEquals(failures.size, system.copies.size)
    }

    @Test
    fun aRefusedPutMakesNoCopy() {
        val tooLarge = put("x", ByteArray(16_385))
        for (request in listOf(put(".x", SECRET), put("x", SECRET, 4), tooLarge)) {
            assertWiped("refused", plugin.make(request))
        }
        val cut = put("token", SECRET).let { Request(1, it.payload + 0) }
        assertWiped("malformed", plugin.make(cut))
        assertEquals(0, system.copies.size)
    }

    /** The bridge zero-fills the payload of a cancelled call while its put still works. */
    @Test
    fun aCancelledPutNeverSealsZeros() {
        plugin.ask(put("token", SECRET))
        system.steps.reset()
        plugin.ask(put("token", SECRET))
        // The cancel comes with the rename: too late, so the new secret is there, and is whole.
        val rename = system.steps.seen.indexOf("rename")
        system.steps.hold(rename)
        val made = plugin.makeBeside(put("token", OTHER), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.cancel(made)
        system.steps.awaitReturn()
        assertTrue(isZeroFilled(made.call.payload))
        system.steps.letGo()
        assertEquals(found(OTHER), plugin.askUntilFree(get("token")))
        assertWiped("cancelled", made)
    }

    /** Nothing was answered or cancelled then, so the bridge has not wiped the payload yet. */
    @Test
    fun aDetachedPutsPayloadIsZeroFilled() {
        system.steps.hold(0)
        val made = plugin.makeBeside(put("token", SECRET), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.onDetach()
        system.steps.awaitReturn()
        assertTrue(isZeroFilled(made.call.payload))
        system.steps.letGo()
        made.answer()
        assertWiped("detached", made)
    }

    @Test
    fun aCancelledGetIsZeroFilled() {
        plugin.ask(put("token", SECRET))
        system.steps.reset()
        plugin.ask(get("token"))
        system.replies.clear()
        for (step in system.steps.seen.indices) {
            system.steps.hold(step)
            val made = plugin.makeBeside(get("token"), system.steps)
            assertTrue(system.steps.awaitHeld())
            plugin.cancel(made)
            system.steps.awaitReturn()
            system.steps.letGo()
            plugin.askUntilFree(security())
            assertWiped("step $step", made)
            assertEquals("a reply was made", step + 1, system.replies.size)
        }
    }

    @Test
    fun aDetachedGetIsZeroFilled() {
        plugin.ask(put("token", SECRET))
        system.steps.hold(0)
        val made = plugin.makeBeside(get("token"), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.onDetach()
        system.steps.letGo()
        assertEquals(refused(StoreErrorCode.CANCELLED), made.answer())
        assertEquals(1, system.replies.size)
        assertWiped("detached", made)
    }

    /** What the store reads is zero-filled also when its reply could not be made. */
    @Test
    fun theStoreGivesOutOneArray() {
        plugin.ask(put("token", SECRET))
        val secret = checkNotNull(system.store().get("token", Switches(ANY)))
        assertTrue(system.ciphers.secrets.last() === secret)
    }

    private companion object {
        val SECRET = "the secret".toByteArray()
        val OTHER = "the other one".toByteArray()
    }
}
