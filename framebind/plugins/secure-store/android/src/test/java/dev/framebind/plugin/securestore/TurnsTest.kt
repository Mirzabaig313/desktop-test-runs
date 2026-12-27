package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout

/** What waits, what is busy, what a cancel and the end of an activity leave. */
class TurnsTest {
    @get:Rule val temporary = TemporaryFolder()

    /** A turn that is never given back hangs the next call: a hang guard for that. */
    @get:Rule val hangGuard: Timeout = Timeout.seconds(3 * HANG_S)

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    private val everyCall = listOf(
        put("another", NEW), put("token", NEW), get("token"), delete("token"), clear(), security(),
    )

    /**
     * Holds each call at each of its steps and cancels it there: the plugin lets go at once, is
     * busy until the step went on, and then holds the old secret or the new one.
     */
    @Test
    fun aCancelAtEachStepLeavesAWholeStore() {
        for (request in everyCall) {
            var step = 0
            while (cancelAt(request, step)) step++
            assertTrue("method ${request.method} makes steps", step > 0)
        }
    }

    /** False when the call has no such step. */
    private fun cancelAt(request: Request, step: Int): Boolean {
        val system = FakeSystem(temporary.newFolder())
        val plugin = system.plugin()
        val what = "method ${request.method}, step $step"
        assertEquals(DONE, plugin.ask(put("token", OLD)))
        system.steps.hold(step)
        val made = plugin.makeBeside(request, system.steps)
        if (!system.steps.awaitHeld()) return false
        plugin.cancel(made)
        system.steps.awaitReturn()
        for (other in everyCall + unlock()) {
            assertEquals(what, refused(StoreErrorCode.BUSY), plugin.ask(other))
        }
        system.steps.letGo()
        val left = plugin.askUntilFree(get("token"))
        val allowed = when (request.method) {
            SecureStorePlugin.PUT -> setOf(found(OLD), found(NEW))
            SecureStorePlugin.DELETE, SecureStorePlugin.CLEAR -> setOf(found(OLD), NOTHING)
            else -> setOf(found(OLD))
        }
        assertTrue("$what: $left", left in allowed)
        assertFalse("$what: a cancelled call is answered", made.hasAnswer)
        return true
    }

    @Test
    fun aPutCancelledBeforeItStoresStoresNothing() {
        plugin.ask(put("token", OLD))
        system.steps.reset()
        plugin.ask(put("token", OLD))
        val rename = system.steps.seen.indexOf("rename")
        for (step in 0 until rename) {
            system.steps.hold(step)
            val made = plugin.makeBeside(put("token", NEW), system.steps)
            assertTrue(system.steps.awaitHeld())
            plugin.cancel(made)
            system.steps.letGo()
            assertEquals("step $step", found(OLD), plugin.askUntilFree(get("token")))
            assertEquals(listOf("token.blob"), system.files())
        }
    }

    @Test
    fun aCallCancelledFirstDoesNothing() {
        val made = plugin.prepare(put("token", NEW))
        // The cancel comes once `onCall` runs, and before the plugin took a turn.
        system.steps.reset()
        val late = object : Plugin by plugin {
            override fun onCall(call: PluginCall) {
                plugin.cancel(made)
                plugin.onCall(call)
            }
        }
        PluginTesting.runOnCall(late, made.call)
        assertFalse(made.hasAnswer)
        assertEquals(emptyList<String>(), system.steps.seen)
        assertEquals("the turn is free", NOTHING, plugin.ask(get("token")))
    }

    @Test
    fun aCallBehindAStuckOneIsBusy() {
        plugin.ask(put("token", OLD))
        system.steps.hold(0)
        val stuck = plugin.makeBeside(get("token"), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.cancel(stuck)
        system.steps.awaitReturn()
        // A message that does not decode is told so all the same, and a bad name is not.
        val malformed = plugin.ask(Request(2, byteArrayOf(9)))
        assertEquals(PluginAnswer.BadMessage, malformed)
        assertEquals(refused(StoreErrorCode.BUSY), plugin.ask(get(".bad")))
        assertEquals("another cancel frees nothing", 1, system.steps.seen.size)
        plugin.onCancel(stuck.call.id)
        assertEquals(refused(StoreErrorCode.BUSY), plugin.ask(get("token")))
        system.steps.letGo()
        assertEquals(found(OLD), plugin.askUntilFree(get("token")))
    }

    /** Two activities of one process: a call that somebody waits for holds the other's back. */
    @Test
    fun aCallBehindAWantedOneWaits() {
        plugin.ask(put("token", OLD))
        val second = system.plugin()
        val order = Collections.synchronizedList(ArrayList<String>())
        system.steps.hold(0)
        val first = plugin.makeBeside(put("token", NEW), system.steps)
        assertTrue(system.steps.awaitHeld())
        val waits = CountDownLatch(1)
        val waiting = thread(isDaemon = true) {
            waits.countDown()
            order += "get ${second.ask(get("token")) == found(NEW)}"
        }
        assertTrue(waits.await(HANG_S, TimeUnit.SECONDS))
        order += "let go"
        system.steps.letGo()
        assertEquals(DONE, first.answer())
        waiting.join(TimeUnit.SECONDS.toMillis(HANG_S))
        assertEquals(listOf("let go", "get true"), order)
    }

    /** The same id in two hosts is two calls. */
    @Test
    fun aCancelInOneActivityLeavesTheOther() {
        val second = system.plugin()
        system.steps.hold(0)
        val made = plugin.makeBeside(put("token", NEW), system.steps)
        assertTrue(system.steps.awaitHeld())
        second.onCancel(made.call.id)
        system.steps.letGo()
        assertEquals(DONE, made.answer())
    }

    @Test
    fun aDetachLeavesItsWork() {
        plugin.ask(put("token", OLD))
        val second = system.plugin()
        system.steps.hold(0)
        val made = plugin.makeBeside(put("token", NEW), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.onDetach()
        system.steps.awaitReturn()
        assertEquals(refused(StoreErrorCode.BUSY), second.ask(get("token")))
        assertEquals(1, system.steps.seen.size)
        system.steps.letGo()
        assertEquals("nothing is stored", found(OLD), second.askUntilFree(get("token")))
        assertEquals(refused(StoreErrorCode.CANCELLED), made.answer())
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(get("token")))
    }

    @Test
    fun aSecretReadForNobodyIsNotGivenOut() {
        plugin.ask(put("token", OLD))
        system.steps.hold(0)
        val made = plugin.makeBeside(get("token"), system.steps)
        assertTrue(system.steps.awaitHeld())
        plugin.onDetach()
        system.steps.letGo()
        assertEquals(refused(StoreErrorCode.CANCELLED), made.answer())
    }

    @Test
    fun everyPluginOfTheProcessSharesTheTurns() {
        assertSame(SecureStorePlugin().turns, SecureStorePlugin().turns)
    }

    /** It waits behind a call of another activity as its own one ends. */
    @Test
    fun aCallThatStillWaitsAtTheEndNeverRuns() {
        val second = system.plugin()
        plugin.ask(put("token", OLD))
        system.steps.hold(0)
        val first = plugin.makeBeside(get("token"), system.steps)
        assertTrue(system.steps.awaitHeld())
        val waiting = second.prepare(clear())
        val returned = CountDownLatch(1)
        thread(isDaemon = true) {
            PluginTesting.runOnCall(second, waiting.call)
            returned.countDown()
        }
        // The first call's thread, which waits for its work, and this one, which waits for a turn.
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(HANG_S)
        while (system.turns.waiting < 2) check(System.nanoTime() < end) { "it does not wait" }
        second.onDetach()
        assertTrue(returned.await(HANG_S, TimeUnit.SECONDS))
        system.steps.letGo()
        assertEquals(found(OLD), first.answer())
        assertEquals("nothing was cleared", found(OLD), plugin.ask(get("token")))
        assertTrue(PluginTesting.unrunForTest(plugin, plugin.prepare(clear()).call))
        assertEquals(found(OLD), plugin.ask(get("token")))
    }

    @Test
    fun aPluginAttachedAgainWorks() {
        plugin.onDetach()
        plugin.onDetach()
        plugin.onAttach(TestPluginHost())
        assertEquals(DONE, plugin.ask(put("token", OLD)))
    }

    @Test
    fun anUnlockRunsBesideAnotherCall() {
        plugin.ask(put("token", OLD))
        system.steps.hold(0)
        val unlock = plugin.make(unlock())
        assertTrue("it is not waited for", system.steps.awaitHeld())
        assertEquals(DONE, plugin.ask(put("token", NEW)))
        assertEquals(found(NEW), plugin.ask(get("token")))
        assertFalse(unlock.hasAnswer)
        system.steps.letGo()
        assertEquals(DONE, unlock.answer())
        assertEquals("a next one", DONE, plugin.ask(unlock()))
    }

    @Test
    fun aSecondUnlockIsBusy() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("token", OLD))
        system.steps.hold(0)
        val first = plugin.make(unlock())
        assertTrue(system.steps.awaitHeld())
        assertEquals(refused(StoreErrorCode.BUSY), plugin.ask(unlock()))
        assertEquals(refused(StoreErrorCode.TOO_WEAK), plugin.ask(unlock(4)))
        assertEquals(refused(StoreErrorCode.NO_HARDWARE), plugin.ask(unlock(HARDWARE)))
        // A cancel does not end it, so the turn stays taken.
        plugin.cancel(first)
        assertEquals(refused(StoreErrorCode.BUSY), plugin.ask(unlock()))
        system.steps.letGo()
        assertEquals(DONE, plugin.askUntilFree(unlock()))
        assertFalse(first.hasAnswer)
    }

    @Test
    fun aThreadThatIsRefusedIsUnavailable() {
        val refused = refused(StoreErrorCode.UNAVAILABLE)
        system.threadFailure = IllegalStateException("pthread_create")
        assertEquals(refused, plugin.ask(put("token", OLD)))
        assertEquals(refused, plugin.ask(unlock()))
        system.threadFailure = OutOfMemoryError()
        val made = plugin.prepare(put("token", OLD))
        assertTrue(runCatching { PluginTesting.runOnCall(plugin, made.call) }.isFailure)
        assertEquals(refused, made.answer())
        system.threadFailure = null
        assertEquals("the turns are free", DONE, plugin.ask(unlock()))
        assertEquals(DONE, plugin.ask(put("token", OLD)))
        assertTrue(system.copies.all(PluginTesting::isZeroFilled))
    }

    @Test
    fun aFatalErrorIsAnsweredAndFreesTheTurn() {
        system.keys.findFailure = OutOfMemoryError()
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(put("token", OLD)))
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(unlock()))
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(HANG_S)
        // It goes on after the answer: the app has no memory left, and hears of it.
        while (system.deaths.size < 2) check(System.nanoTime() < end) { "it was swallowed" }
        system.keys.findFailure = null
        assertEquals(DONE, plugin.ask(put("token", OLD)))
    }

    /** The turn is free as the answer goes out, so no call of the app's is busy for nothing. */
    @Test
    fun aCancelWithTheAnswerBusiesNothing() {
        val next = LinkedBlockingQueue<PluginAnswer>()
        for (request in listOf(get("token"), unlock())) {
            val id = 900L + request.method
            val payload = request.payload.copyOf()
            val call = PluginTesting.forTest(plugin, id, request.method, payload) {
                plugin.onCancel(id)
                next += plugin.ask(request)
            }
            PluginTesting.runOnCall(plugin, call)
            val expected = if (request.method == SecureStorePlugin.GET) NOTHING else DONE
            assertEquals(expected, next.poll(HANG_S, TimeUnit.SECONDS))
        }
    }

    @Test
    fun theWorkRunsOnThreadsOfItsOwn() {
        val threads = Collections.synchronizedSet(HashSet<String>())
        system.isUserUnlocked = { threads.add(Thread.currentThread().name) || true }
        plugin.ask(get("token"))
        assertEquals(setOf("framebind-store-work"), threads)
        plugin.ask(unlock())
        assertEquals(setOf("framebind-store-work", "framebind-store-unlock"), threads)
    }

    @Test
    fun theChannelIsTheRustHalfs() {
        assertEquals("framebind.secure_store", plugin.channel)
        assertEquals(16_512, plugin.maxMessage)
        assertTrue(plugin.sensitive)
        assertFalse(plugin.runsOnMain)
        assertEquals(1, plugin.concurrency)
    }

    private companion object {
        val OLD = "the old secret".toByteArray()
        val NEW = "the new secret".toByteArray()
    }
}
