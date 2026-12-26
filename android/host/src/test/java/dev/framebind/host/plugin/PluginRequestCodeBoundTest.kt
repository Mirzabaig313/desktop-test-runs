package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Permission requests and activity results share [PluginBridge.MAX_PENDING_REQUESTS] request
 * codes. With every code pending, a new request is answered at once on the main thread (no
 * permission, `RESULT_CANCELED` and no data) and never reaches the platform. The main thread is
 * a direct executor here, so each request runs on the thread that makes it.
 */
class PluginRequestCodeBoundTest {
    private val direct = Executor { it.run() }
    private val native = FakeNative()
    private val platform = FakePlatform()
    private val plugin = TestPlugin("framebind.codes", native.log)
    private var bridge: PluginBridge? = null

    /** Counts the codes `allocateCode` looks at ([PluginBridge.onCodeProbe]). */
    private val probes = AtomicInteger()

    @After
    fun tearDown() {
        bridge?.shutdown()
    }

    /** Runs [block] on a daemon thread of its own; the bounded join is a hang guard. */
    private fun runGuarded(block: () -> Unit) {
        val thread = Thread(block, "request-at-the-bound").apply { isDaemon = true }
        thread.start()
        thread.join(TimeUnit.SECONDS.toMillis(5))
        assertFalse("the request never returned", thread.isAlive)
    }

    /** A bridge whose first request code is [FIRST_REQUEST_CODE] + [offset]. */
    private fun start(offset: Int = 0): PluginBridge {
        val startAt = object : Random() {
            override fun nextBits(bitCount: Int) = 0
            override fun nextInt(until: Int) = offset
        }
        val b = PluginBridge.start(
            listOf(plugin), direct, null, platform, random = startAt,
        ) { native }!!
        b.onCodeProbe = { probes.incrementAndGet() }
        bridge = b
        return b
    }

    /** Fills every request code with a permission request that is never answered. */
    private fun fillEveryCode(host: PluginHost) {
        repeat(PluginBridge.MAX_PENDING_REQUESTS) { host.requestPermission("p") {} }
        assertEquals(PluginBridge.MAX_PENDING_REQUESTS, platform.permissionRequests.size)
    }

    @Test(timeout = 60_000)
    fun aRequestWithEveryCodePendingIsAnsweredAtOnceAndNeverReachesThePlatform() {
        start()
        val host = plugin.host!!
        fillEveryCode(host)
        val granted = LinkedBlockingQueue<Boolean>()
        val results = LinkedBlockingQueue<Pair<Int, Intent?>>()
        probes.set(0)
        runGuarded {
            host.requestPermission("q") { granted += it }
            host.startForResult(Intent()) { code, data -> results += code to data }
        }
        assertEquals(listOf(false), granted.toList())
        val (code, data) = results.single()
        assertEquals(Activity.RESULT_CANCELED, code)
        assertNull(data)
        assertEquals(PluginBridge.MAX_PENDING_REQUESTS, platform.permissionRequests.size)
        assertTrue(platform.activityStarts.isEmpty())
        assertEquals("refused by the count, with no code looked at", 0, probes.get())
    }

    @Test(timeout = 60_000)
    fun aCodeFreedInTheMiddleOfTheRangeIsTheNextOneGiven() {
        val b = start()
        val host = plugin.host!!
        fillEveryCode(host)
        val freed = FIRST_REQUEST_CODE + 100
        assertTrue(b.onPermissionResult(freed, true))
        probes.set(0)
        runGuarded { host.startForResult(Intent()) { _, _ -> } }
        assertEquals(freed, platform.activityStarts.single().second)
        assertEquals("the lap passed the 100 pending codes before it", 101, probes.get())
        val refused = LinkedBlockingQueue<Boolean>()
        runGuarded { host.requestPermission("r") { refused += it } }
        assertEquals("full again", listOf(false), refused.toList())
    }

    @Test(timeout = 60_000)
    fun theLapWrapsAtTheLastCodeToFindAFreeOneBelowItsStart() {
        val b = start(offset = 10)
        val host = plugin.host!!
        fillEveryCode(host)
        // The next code to try is the start, FIRST_REQUEST_CODE + 10; the free one is below it.
        val freed = FIRST_REQUEST_CODE + 5
        assertTrue(b.onPermissionResult(freed, true))
        probes.set(0)
        runGuarded { host.startForResult(Intent()) { _, _ -> } }
        assertEquals(freed, platform.activityStarts.single().second)
        // From the start up to the last code, then from the first code up to the free one.
        val lap = (PluginBridge.MAX_PENDING_REQUESTS - 10) + 6
        assertEquals("the lap began at the next code, not the first", lap, probes.get())
    }

    private companion object {
        const val FIRST_REQUEST_CODE = PluginBridge.FIRST_REQUEST_CODE
    }
}
