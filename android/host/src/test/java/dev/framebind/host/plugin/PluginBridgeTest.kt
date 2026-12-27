package dev.framebind.host.plugin

import android.content.Intent
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.random.Random
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The bridge against a fake native side. Plugins "on main" run through a direct executor, so a
 * main-thread plugin runs on the pump thread here and the pump handles one message at a time:
 * a reply to a later message means every earlier one was handled in full.
 */
class PluginBridgeTest {
    private val direct = Executor { it.run() }
    private val native = FakeNative()
    private val platform = FakePlatform()
    private var bridge: PluginBridge? = null
    private val background = Executors.newSingleThreadExecutor()

    @After
    fun tearDown() {
        bridge?.shutdown()
        background.shutdownNow()
    }

    /** Request codes start at the top of the range, so allocation wraps at once. */
    private val lastCode = object : Random() {
        override fun nextBits(bitCount: Int) = 0
        override fun nextInt(until: Int) = until - 1
    }

    private fun start(
        vararg plugins: Plugin,
        joinTimeoutMs: Long = 2_000,
        nanoTime: () -> Long = System::nanoTime,
        afterGateShut: (() -> Unit)? = null,
    ): PluginBridge {
        val b = PluginBridge.start(
            plugins.toList(), direct, { background }, platform, joinTimeoutMs, lastCode, nanoTime,
            afterGateShut,
        ) { native }
        assertNotNull(b)
        bridge = b
        return b!!
    }

    private fun nextReply(): Reply = native.replies.poll(5, TimeUnit.SECONDS) ?: error("no reply")
    private fun TestPlugin.next(): String =
        seen.poll(5, TimeUnit.SECONDS) ?: error("no hook on $channel")

    @Test
    fun aCallReachesItsPluginAndTheReplyGoesBackOnce() {
        val p = TestPlugin("framebind.echo", native.log)
        p.onCallDo = { c ->
            c.reply(byteArrayOf(9, 8))
            c.reply(byteArrayOf(7))
            c.error(5, "late")
        }
        start(p)
        assertEquals("attach", p.next())
        native.messages += call(42, "framebind.echo", 3, byteArrayOf(1, 2, 3))
        val r = nextReply()
        assertEquals(42L, r.id)
        assertEquals(PluginBridge.REPLY_OK, r.status)
        assertArrayEquals(byteArrayOf(9, 8), r.payload)
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        assertEquals(42L, c.id)
        assertEquals(3, c.method)
        assertFalse(c.sensitive)
        assertArrayEquals("a plain payload is left alone", byteArrayOf(1, 2, 3), c.payload)

        // A second call: by its reply, the first call's later replies would have arrived.
        native.messages += call(43, "framebind.echo", 3, ByteArray(0))
        assertEquals(43L, nextReply().id)
        // The last deliveries are posted just after that reply; shutdown would skip them.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (native.delivers.get() < 4) {
            assertTrue("deliveries missing", System.nanoTime() < deadline)
            Thread.yield()
        }
        bridge!!.shutdown()
        assertTrue("one reply per call", native.replies.isEmpty())
        // One delivery per message the wait returned, and one per reply Rust took.
        assertEquals(4, native.delivers.get())
        assertEquals(4, platform.delivered.get())
    }

    @Test
    fun aCallForAnUnknownChannelIsAnsweredMissing() {
        start(TestPlugin("framebind.a", native.log))
        native.messages += call(7, "framebind.nobody", 1, byteArrayOf(1))
        val r = nextReply()
        assertEquals(7L, r.id)
        assertEquals(4, r.status)
        assertEquals(PluginBridge.REPLY_MISSING, r.status)
        assertNull(r.payload)
    }

    @Test
    fun aPluginThatThrowsIsAnsweredWithItsClassNameOnly() {
        val p = TestPlugin("framebind.boom", native.log)
        p.onCallDo = { throw IllegalStateException("secret detail") }
        start(p)
        native.messages += call(1, "framebind.boom", 0, ByteArray(0))
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals(3, r.status)
        assertEquals(-1, r.code)
        assertEquals("IllegalStateException", r.message)
        assertNull(r.payload)
    }

    @Test
    fun cancelListenAndUnlistenReachThePlugin() {
        val p = object : TestPlugin("framebind.hooks", native.log) {
            override fun onCancel(callId: Long) {
                super.onCancel(callId)
                // Swallowed: the pump goes on.
                throw IllegalStateException()
            }
        }
        start(p)
        assertEquals("attach", p.next())
        native.messages += listen("framebind.hooks")
        native.messages += cancel(99, "framebind.hooks")
        native.messages += unlisten("framebind.hooks")
        // For another channel: ignored.
        native.messages += cancel(5, "framebind.other")
        native.messages += listen("framebind.other")
        assertEquals("listen", p.next())
        assertEquals("cancel=99", p.next())
        assertEquals("unlisten", p.next())
        native.messages += call(1, "framebind.hooks", 0, ByteArray(0))
        p.calls.poll(5, TimeUnit.SECONDS) ?: fail("pump stopped after a throwing hook")
        assertTrue(p.seen.isEmpty())
    }

    @Test
    fun emitIsDroppedUnlessListening() {
        val p = TestPlugin("framebind.ticks", native.log)
        start(p)
        assertEquals("attach", p.next())
        val host = p.host!!
        host.emit(1, byteArrayOf(1))
        assertTrue("dropped before listen", native.events.isEmpty())

        native.messages += listen("framebind.ticks")
        assertEquals("listen", p.next())
        host.emit(2, byteArrayOf(2, 2))
        val e = native.events.poll(5, TimeUnit.SECONDS)!!
        assertEquals("framebind.ticks", e.channel)
        assertEquals(2, e.event)
        assertArrayEquals(byteArrayOf(2, 2), e.payload)

        native.messages += unlisten("framebind.ticks")
        assertEquals("unlisten", p.next())
        host.emit(3, byteArrayOf(3))
        assertTrue("dropped after unlisten", native.events.isEmpty())
    }

    @Test
    fun emitSaysWhetherRustTookTheEvent() {
        val p = TestPlugin("framebind.ticks", native.log, maxMessage = 2)
        start(p)
        assertEquals("attach", p.next())
        val host = p.host!!
        assertFalse("before the listen", host.emit(1, byteArrayOf(1)))
        native.messages += listen("framebind.ticks")
        assertEquals("listen", p.next())
        assertTrue(host.emit(2, byteArrayOf(2)))
        assertFalse("over the limit", host.emit(3, byteArrayOf(3, 3, 3)))
        native.takesEvents = false
        assertFalse("Rust's listener has left", host.emit(4, byteArrayOf(4)))
        native.takesEvents = true
        bridge!!.shutdown()
        assertFalse("after shutdown", host.emit(5, byteArrayOf(5)))
    }

    @Test
    fun duplicateChannelNamesFailAtStartUp() {
        for (plugins in listOf(
            listOf(
                TestPlugin("framebind.same", native.log),
                TestPlugin("framebind.same", native.log),
            ),
            listOf(TestPlugin("", native.log)),
        )) {
            var opened = false
            try {
                PluginBridge.start(plugins, direct, { background }, platform) {
                    opened = true
                    native
                }
                fail("started")
            } catch (e: IllegalStateException) {
                // expected
            }
            assertFalse("the native side was opened", opened)
            assertTrue("a plugin was attached", plugins.all { it.seen.isEmpty() })
        }
        assertTrue(native.log.isEmpty())
    }

    @Test
    fun anUndecodableMessageIsDroppedAndThePumpKeepsRunning() {
        val p = TestPlugin("framebind.ok", native.log)
        p.onCallDo = { it.reply() }
        start(p)
        // An unknown kind, an empty message, a call cut inside its id, a listen with trailing
        // bytes: dropped.
        native.messages += byteArrayOf(9, 1, 2)
        native.messages += ByteArray(0).copyOf()
        native.messages += byteArrayOf(0, 1, 2)
        native.messages += MessageWriter().u8(2).str("framebind.ok").u8(0).finish()
        // A call whose id was read but whose channel is not UTF-8: answered "bad message".
        native.messages += MessageWriter().u8(0).u64(11).u32(1).u8(0xff).finish()
        val bad = nextReply()
        assertEquals(11L, bad.id)
        assertEquals(PluginBridge.REPLY_BAD_MESSAGE, bad.status)
        native.messages += call(12, "framebind.ok", 0, ByteArray(0))
        val r = nextReply()
        assertEquals(12L, r.id)
        assertEquals(PluginBridge.REPLY_OK, r.status)
        assertEquals(listOf("attach"), p.seen.toList())
    }

    @Test
    fun sensitivePayloadsAreZeroFilledAfterUse() {
        val secret = byteArrayOf(5, 6, 7, 8)
        val replyBytes = byteArrayOf(1, 2, 3)
        val seenDuringCall = LinkedBlockingQueue<ByteArray>()
        val main = TestPlugin("framebind.secret", native.log, sensitive = true)
        main.onCallDo = { c ->
            seenDuringCall += c.payload.copyOf()
            c.reply(replyBytes)
        }
        val bgReply = byteArrayOf(4, 4)
        val bg = TestPlugin(
            "framebind.secret.bg", native.log, runsOnMain = false, sensitive = true,
        )
        bg.onCallDo = { c ->
            seenDuringCall += c.payload.copyOf()
            c.reply(bgReply)
        }
        val plain = TestPlugin("framebind.plain", native.log)
        plain.onCallDo = { it.reply() }
        start(main, bg, plain)

        val raw = call(1, "framebind.secret", 0, secret, sensitive = true)
        native.messages += raw
        assertArrayEquals(byteArrayOf(1, 2, 3), nextReply().payload)
        // By the next call's reply, the first onCall has returned.
        native.messages += call(2, "framebind.plain", 0, ByteArray(0))
        assertEquals(2L, nextReply().id)
        assertArrayEquals(
            "the plugin saw the payload",
            secret,
            seenDuringCall.poll(5, TimeUnit.SECONDS),
        )
        val mainCall = main.calls.poll(5, TimeUnit.SECONDS)!!
        assertTrue(mainCall.sensitive)
        assertTrue("the message from Rust", isZeroFilled(raw))
        assertTrue("the call's payload", isZeroFilled(mainCall.payload))
        assertTrue("the reply", isZeroFilled(replyBytes))

        val rawBg = call(3, "framebind.secret.bg", 0, secret, sensitive = true)
        native.messages += rawBg
        assertArrayEquals(byteArrayOf(4, 4), nextReply().payload)
        // The reply ran on the background thread: once it is idle, the reply has returned.
        background.submit {}.get(5, TimeUnit.SECONDS)
        // And by the next call's reply, the pump has wiped the message.
        native.messages += call(4, "framebind.plain", 0, ByteArray(0))
        assertEquals(4L, nextReply().id)
        assertArrayEquals(
            "the plugin saw the payload",
            secret,
            seenDuringCall.poll(5, TimeUnit.SECONDS),
        )
        val bgCall = bg.calls.poll(5, TimeUnit.SECONDS)!!
        assertTrue("the message from Rust", isZeroFilled(rawBg))
        assertTrue("the call's payload", isZeroFilled(bgCall.payload))
        assertTrue("the reply", isZeroFilled(bgReply))
    }

    @Test
    fun shutdownClosesJoinsDetachesInReverseAndReleasesOnce() {
        val a = TestPlugin("framebind.a", native.log)
        val b = TestPlugin("framebind.b", native.log)
        val b2 = start(a, b)
        b2.shutdown()
        b2.shutdown()
        assertEquals(
            listOf(
                "attach:framebind.a", "attach:framebind.b", "close", "wait-null",
                "detach:framebind.b", "detach:framebind.a", "release",
            ),
            native.log.toList(),
        )
        assertEquals(1, native.closes.get())
        assertEquals(1, native.releases.get())
    }

    @Test
    fun repliesAfterShutdownDoNotTouchNative() {
        val p = TestPlugin("framebind.late", native.log, sensitive = true)
        start(p)
        native.messages += listen("framebind.late")
        assertEquals("attach", p.next())
        assertEquals("listen", p.next())
        native.messages += call(1, "framebind.late", 0, ByteArray(0), sensitive = true)
        val pending = p.calls.poll(5, TimeUnit.SECONDS)!!
        val sensitiveRaw = call(2, "framebind.late", 0, byteArrayOf(1), sensitive = true)
        native.messages += sensitiveRaw
        val pendingSecret = p.calls.poll(5, TimeUnit.SECONDS)!!
        bridge!!.shutdown()
        val delivers = native.delivers.get()

        pending.reply(byteArrayOf(1))
        pending.error(1, "x")
        val lateSecret = byteArrayOf(9, 9)
        pendingSecret.reply(lateSecret)
        p.host!!.emit(1, byteArrayOf(1))
        assertTrue("a late sensitive reply is still wiped", isZeroFilled(lateSecret))
        assertTrue("the abandoned call's payload", isZeroFilled(pendingSecret.payload))
        assertTrue(native.replies.isEmpty())
        assertTrue(native.events.isEmpty())
        assertEquals(delivers, native.delivers.get())
        assertFalse(native.log.toString(), native.log.any { it.endsWith("-after-release") })
        assertFalse(native.log.toString(), native.log.contains("reply-start"))
    }

    @Test(timeout = 30_000)
    fun aReplyInFlightHoldsTheReleaseBack() {
        val p = TestPlugin("framebind.slow", native.log)
        // A budget no stalled machine runs out of: the release waits for the reply, not the clock.
        start(p, joinTimeoutMs = 60_000)
        native.messages += call(1, "framebind.slow", 0, ByteArray(0))
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        val gate = CountDownLatch(1)
        val entered = CountDownLatch(1)
        native.replyGate = gate
        native.replyEntered = entered
        val replier = Thread { c.reply() }
        replier.start()
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        val closer = Thread { bridge!!.shutdown() }
        closer.start()
        // Shutdown has run up to its wait for the reply in flight.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (!native.log.contains("detach:framebind.slow")) {
            assertTrue("shutdown stalled", System.nanoTime() < deadline)
            Thread.yield()
        }
        gate.countDown()
        replier.join(5_000)
        closer.join(5_000)
        val log = native.log.toList()
        assertTrue(log.toString(), log.indexOf("release") > log.indexOf("reply-end"))
        assertEquals(1, native.releases.get())
    }

    @Test
    fun aPumpThatDoesNotEndKeepsItsHandle() {
        val stuck = CountDownLatch(1)
        val p = TestPlugin("framebind.stuck", native.log)
        // A main-thread plugin runs on the pump here: blocking it blocks the pump.
        p.onCallDo = { stuck.await(5, TimeUnit.SECONDS) }
        val b = start(p, joinTimeoutMs = 50)
        native.messages += call(1, "framebind.stuck", 0, ByteArray(0))
        p.calls.poll(5, TimeUnit.SECONDS)!!
        b.shutdown()
        stuck.countDown()
        assertEquals(
            "leaked, not released, while the pump may still use it",
            0,
            native.releases.get(),
        )
        assertTrue(native.log.contains("detach:framebind.stuck"))
    }

    @Test
    fun foregroundReachesThePlugin() {
        val p = TestPlugin("framebind.fg", native.log)
        val b = start(p)
        assertEquals("attach", p.next())
        b.foreground(false)
        assertEquals("foreground=false", p.next())
        b.foreground(true)
        assertEquals("foreground=true", p.next())
    }

    @Test
    fun permissionResultsGoToTheirCallbackOnce() {
        val p = TestPlugin("framebind.perm", native.log)
        val b = start(p)
        val results = LinkedBlockingQueue<Boolean>()
        p.host!!.requestPermission("android.permission.CAMERA") { results += it }
        p.host!!.requestPermission("android.permission.RECORD_AUDIO") { results += it }
        val (perm1, code1) = platform.permissionRequests.poll(5, TimeUnit.SECONDS)!!
        val (perm2, code2) = platform.permissionRequests.poll(5, TimeUnit.SECONDS)!!
        assertEquals("android.permission.CAMERA", perm1)
        assertEquals("android.permission.RECORD_AUDIO", perm2)
        // The injected random source starts at the top of the range: allocation wraps.
        assertEquals(0xffff, code1)
        assertEquals(0x7000, code2)
        assertFalse("below the bridge's range: not ours", b.onPermissionResult(0x10, true))
        assertTrue(b.onPermissionResult(code2, false))
        assertTrue(b.onPermissionResult(code1, true))
        // A second result, and one for a code in the range that is not pending (a stale result
        // after a recreate): taken, and ignored.
        assertTrue(b.onPermissionResult(code1, true))
        assertTrue(b.onPermissionResult(0x7123, true))
        assertEquals(listOf(false, true), results.toList())
    }

    @Test
    fun activityResultsGoToTheirCallbackOnce() {
        val p = TestPlugin("framebind.pick", native.log)
        val b = start(p)
        val results = LinkedBlockingQueue<Pair<Int, Intent?>>()
        val intent = Intent()
        p.host!!.startForResult(intent) { code, data -> results += code to data }
        val (sent, code) = platform.activityStarts.poll(5, TimeUnit.SECONDS)!!
        assertTrue("the plugin's own intent", sent === intent)
        assertEquals(0xffff, code)
        p.host!!.requestPermission("android.permission.CAMERA") {}
        assertEquals(
            "one code space for both",
            0x7000,
            platform.permissionRequests.poll(5, TimeUnit.SECONDS)!!.second,
        )
        assertFalse("not ours", b.onActivityResult(0x6fff, 1, null))
        assertTrue(b.onActivityResult(code, 7, null))
        assertTrue(b.onActivityResult(code, 8, null))
        assertTrue("a stale code", b.onActivityResult(0x7abc, 9, null))
        assertEquals(listOf<Pair<Int, Intent?>>(7 to null), results.toList())
    }

    @Test
    fun resultsAfterShutdownAreDropped() {
        val p = TestPlugin("framebind.late", native.log)
        val b = start(p)
        val results = LinkedBlockingQueue<Any>()
        p.host!!.requestPermission("android.permission.CAMERA") { results += it }
        p.host!!.startForResult(Intent()) { code, _ -> results += code }
        val permCode = platform.permissionRequests.poll(5, TimeUnit.SECONDS)!!.second
        val activityCode = platform.activityStarts.poll(5, TimeUnit.SECONDS)!!.second
        b.shutdown()
        assertTrue(b.onPermissionResult(permCode, true))
        assertTrue(b.onActivityResult(activityCode, 1, null))
        // And no new request is made.
        p.host!!.requestPermission("android.permission.CAMERA") { results += it }
        assertTrue(results.isEmpty())
        assertTrue(platform.permissionRequests.isEmpty())
    }

    @Test
    fun aPluginThatThrowsAnErrorIsAnsweredToo() {
        val p = object : TestPlugin("framebind.todo", native.log) {
            override fun onListen() {
                super.onListen()
                throw AssertionError("swallowed")
            }
        }
        p.onCallDo = { TODO("secret detail") }
        start(p)
        native.messages += listen("framebind.todo")
        native.messages += call(1, "framebind.todo", 0, ByteArray(0))
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals(PluginBridge.REPLY_PLUGIN_ERROR, r.status)
        assertEquals(-1, r.code)
        assertEquals("NotImplementedError", r.message)
        assertEquals("attach", p.next())
        assertEquals("listen", p.next())
        // The pump survived both.
        native.messages += call(2, "framebind.todo", 0, ByteArray(0))
        assertEquals(2L, nextReply().id)
    }

    @Test
    fun aVirtualMachineErrorIsAnsweredThenRethrown() {
        val p = TestPlugin("framebind.oom", native.log, runsOnMain = false)
        p.onCallDo = { throw OutOfMemoryError() }
        val thrown = LinkedBlockingQueue<Throwable>()
        val handler = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { _, e -> thrown += e }
        try {
            start(p)
            native.messages += call(1, "framebind.oom", 0, ByteArray(0))
            val r = nextReply()
            assertEquals(PluginBridge.REPLY_PLUGIN_ERROR, r.status)
            assertEquals("OutOfMemoryError", r.message)
            assertTrue(thrown.poll(5, TimeUnit.SECONDS) is OutOfMemoryError)
        } finally {
            Thread.setDefaultUncaughtExceptionHandler(handler)
        }
    }

    @Test
    fun theShutGateRefusesRepliesAndEvents() {
        val p = TestPlugin("framebind.gate", native.log)
        var tried = false
        lateinit var pending: PluginCall
        start(p, afterGateShut = {
            // Neither is stopped by an earlier check: the plugin still listens, the call is
            // still pending. Only the gate stands between them and native code.
            p.host!!.emit(1, byteArrayOf(1))
            pending.reply(byteArrayOf(2))
            tried = true
        })
        native.messages += listen("framebind.gate")
        assertEquals("attach", p.next())
        assertEquals("listen", p.next())
        native.messages += call(1, "framebind.gate", 0, ByteArray(0))
        pending = p.calls.poll(5, TimeUnit.SECONDS)!!
        bridge!!.shutdown()
        assertTrue(tried)
        assertTrue("no event", native.events.isEmpty())
        assertTrue("no reply", native.replies.isEmpty())
        assertFalse(
            native.log.toString(),
            native.log.contains("event") || native.log.contains("reply-start"),
        )
    }

    @Test(timeout = 10_000)
    fun shutdownSharesOneBudget() {
        val stuck = CountDownLatch(1)
        val p = TestPlugin("framebind.bg", native.log, runsOnMain = false)
        p.onCallDo = { stuck.await(30, TimeUnit.SECONDS) }
        // The whole budget is spent once the pump thread has ended, and not before: shutdown's
        // join always sees either a live pump with the budget left, or an ended one.
        val pumpThread = java.util.concurrent.atomic.AtomicReference<Thread?>()
        native.onWaitNull = { pumpThread.set(Thread.currentThread()) }
        val clock = {
            val t = pumpThread.get()
            if (t != null && !t.isAlive) TimeUnit.SECONDS.toNanos(60) else 0L
        }
        val b = start(p, joinTimeoutMs = 60_000, nanoTime = clock)
        native.messages += call(1, "framebind.bg", 0, ByteArray(0))
        p.calls.poll(5, TimeUnit.SECONDS)!!
        // The background call is still running: with a budget of its own, the wait for it
        // would last 60 s and time the test out.
        b.shutdown()
        assertEquals(1L, stuck.count)
        assertTrue("detached all the same", native.log.contains("detach:framebind.bg"))
        assertEquals("the pump ended and nothing was in flight", 1, native.releases.get())
        stuck.countDown()
    }

    @Test
    fun aVirtualMachineErrorInOnDetachStillFinishesShutdown() {
        val a = TestPlugin("framebind.a", native.log, sensitive = true)
        val b = object : TestPlugin("framebind.b", native.log) {
            override fun onDetach() {
                super.onDetach()
                throw OutOfMemoryError()
            }
        }
        val bridge = start(a, b)
        native.messages += call(1, "framebind.a", 0, byteArrayOf(7), sensitive = true)
        val pending = a.calls.poll(5, TimeUnit.SECONDS)!!
        try {
            bridge.shutdown()
            fail("the error was swallowed")
        } catch (e: OutOfMemoryError) {
            // expected, once shutdown has finished
        }
        val log = native.log.toList()
        assertTrue(
            log.toString(),
            log.containsAll(listOf("detach:framebind.b", "detach:framebind.a", "release")),
        )
        assertTrue(log.indexOf("release") > log.indexOf("detach:framebind.a"))
        assertTrue("the pending call was abandoned", isZeroFilled(pending.payload))
        bridge.shutdown()
        assertEquals(1, native.releases.get())
    }

    @Test
    fun anInterruptedShutdownKeepsTheFlagAndTheHandle() {
        val p = TestPlugin("framebind.slow", native.log)
        start(p)
        native.messages += call(1, "framebind.slow", 0, ByteArray(0))
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        val gate = CountDownLatch(1)
        val entered = CountDownLatch(1)
        native.replyGate = gate
        native.replyEntered = entered
        val replier = Thread { c.reply() }
        replier.start()
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        // Interrupted while a reply is in flight: shutdown cannot wait for it, so it leaks the
        // handle, finishes, and leaves the interrupt for its caller.
        Thread.currentThread().interrupt()
        try {
            bridge!!.shutdown()
            assertTrue("the interrupt flag survives", Thread.interrupted())
        } finally {
            Thread.interrupted()
            gate.countDown()
            replier.join(5_000)
        }
        assertTrue(native.log.contains("detach:framebind.slow"))
        assertEquals(0, native.releases.get())
    }

    @Test
    fun aRunningBackgroundCallEndsBeforeDetach() {
        val go = CountDownLatch(1)
        val detached = CountDownLatch(1)
        val p = object : TestPlugin("framebind.bg", native.log, runsOnMain = false) {
            override fun onDetach() {
                detached.countDown()
                super.onDetach()
            }
        }
        p.onCallDo = {
            go.await(5, TimeUnit.SECONDS)
            // A bridge that detached without waiting for this call would detach now; one that
            // waits lets this time out (well inside the 2 s budget) and end first.
            detached.await(200, TimeUnit.MILLISECONDS)
            native.log += "call-end"
        }
        val b = start(p, afterGateShut = { go.countDown() })
        native.messages += call(1, "framebind.bg", 0, ByteArray(0))
        p.calls.poll(5, TimeUnit.SECONDS)!!
        b.shutdown()
        val log = native.log.toList()
        assertTrue(
            log.toString(),
            log.indexOf("call-end") in 0 until log.indexOf("detach:framebind.bg"),
        )
    }

    @Test
    fun aCallOverThePluginsLimitIsRefusedBeforeOnCall() {
        val p = TestPlugin("framebind.small", native.log, maxMessage = 4, sensitive = true)
        p.onCallDo = { it.reply() }
        start(p)
        native.messages += call(
            1, "framebind.small", 0, byteArrayOf(1, 2, 3, 4, 5), sensitive = true,
        )
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals(PluginBridge.REPLY_TOO_LARGE, r.status)
        assertNull(r.payload)
        // At the limit: handed on.
        native.messages += call(
            2, "framebind.small", 0, byteArrayOf(1, 2, 3, 4), sensitive = true,
        )
        val ok = nextReply()
        assertEquals(2L, ok.id)
        assertEquals(PluginBridge.REPLY_OK, ok.status)
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        assertEquals("only the call within the limit reached onCall", 2L, c.id)
        assertTrue(p.calls.isEmpty())
    }

    /**
     * Sends a call flagged [callSays] with [payload] to a plugin that says the other, whose
     * limit is 4 bytes, and checks that it is refused before anything else looks at it.
     */
    private fun assertMismatchRefused(callSays: Boolean, payload: ByteArray) {
        val p = TestPlugin("framebind.odd", native.log, maxMessage = 4, sensitive = !callSays)
        p.onCallDo = { it.reply() }
        val b = start(p)
        val refused = LinkedBlockingQueue<ByteArray>()
        b.afterFlagRefusal = { refused += it }
        val raw = call(1, "framebind.odd", 0, payload, sensitive = callSays)
        native.messages += raw
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals(PluginBridge.REPLY_BAD_MESSAGE, r.status)
        assertNull(r.payload)
        val bytes = refused.poll(5, TimeUnit.SECONDS)!!
        assertEquals(payload.size, bytes.size)
        assertTrue("the refused payload", isZeroFilled(bytes))
        assertEquals("a refused call is pending", 0, b.pendingCalls)
        // The plugin's own flag: handed on, so the pump is done with the refused call.
        native.messages += call(2, "framebind.odd", 0, byteArrayOf(1), sensitive = !callSays)
        val ok = nextReply()
        assertEquals("one answer for the refused call", 2L, ok.id)
        assertEquals(PluginBridge.REPLY_OK, ok.status)
        assertTrue("the message from Rust", isZeroFilled(raw))
        assertEquals("onCall ran for the refused call", listOf(2L), p.calls.map { it.id })
    }

    @Test
    fun aPlainCallToASensitivePluginIsRefused() {
        assertMismatchRefused(callSays = false, payload = byteArrayOf(9, 8, 7))
    }

    @Test
    fun aSensitiveCallToAPlainPluginIsRefused() {
        assertMismatchRefused(callSays = true, payload = byteArrayOf(9, 8, 7))
    }

    @Test
    fun aMismatchedCallOverTheLimitIsABadMessage() {
        assertMismatchRefused(callSays = true, payload = byteArrayOf(9, 8, 7, 6, 5))
    }

    @Test
    fun aReplyOverThePluginsLimitIsAnsweredTooLarge() {
        val big = ByteArray(5) { 7 }
        val p = TestPlugin("framebind.small", native.log, maxMessage = 4, sensitive = true)
        p.onCallDo = { c -> if (c.id == 1L) c.reply(big) else c.reply(byteArrayOf(1, 2, 3, 4)) }
        start(p)
        native.messages += call(1, "framebind.small", 0, ByteArray(0), sensitive = true)
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals("the reply is not sent", PluginBridge.REPLY_TOO_LARGE, r.status)
        assertNull(r.payload)
        assertTrue("a sensitive plugin's refused reply is wiped", isZeroFilled(big))
        native.messages += call(2, "framebind.small", 0, ByteArray(0), sensitive = true)
        val ok = nextReply()
        assertEquals(PluginBridge.REPLY_OK, ok.status)
        assertArrayEquals(byteArrayOf(1, 2, 3, 4), ok.payload)
    }

    @Test
    fun anEventOverThePluginsLimitIsDropped() {
        val p = TestPlugin("framebind.small", native.log, maxMessage = 4)
        start(p)
        native.messages += listen("framebind.small")
        assertEquals("attach", p.next())
        assertEquals("listen", p.next())
        val big = byteArrayOf(1, 2, 3, 4, 5)
        p.host!!.emit(1, big)
        p.host!!.emit(2, byteArrayOf(1, 2, 3, 4))
        val e = native.events.poll(5, TimeUnit.SECONDS)!!
        assertEquals("only the event within the limit", 2, e.event)
        assertTrue(native.events.isEmpty())
        assertTrue("a plain plugin's array is wiped too, sent or dropped", isZeroFilled(big))
    }

    @Test
    fun aSensitivePluginsArraysAreZeroFilled() {
        val p = TestPlugin("framebind.vault", native.log, sensitive = true)
        val reply = byteArrayOf(4, 5)
        p.onCallDo = { it.reply(reply) }
        start(p)
        assertEquals("attach", p.next())
        val host = p.host!!
        // Dropped before listen: wiped all the same.
        val early = byteArrayOf(1, 1)
        host.emit(1, early)
        assertTrue("dropped, and wiped", isZeroFilled(early))
        native.messages += listen("framebind.vault")
        assertEquals("listen", p.next())
        val sent = byteArrayOf(2, 2, 2)
        host.emit(2, sent)
        assertArrayEquals(
            "Rust got the bytes",
            byteArrayOf(2, 2, 2),
            native.events.poll(5, TimeUnit.SECONDS)!!.payload,
        )
        assertTrue("wiped once Rust copied it", isZeroFilled(sent))
        native.messages += call(1, "framebind.vault", 0, byteArrayOf(9, 9), sensitive = true)
        assertArrayEquals(byteArrayOf(4, 5), nextReply().payload)
        native.messages += call(2, "framebind.vault", 0, ByteArray(0), sensitive = true)
        assertEquals(2L, nextReply().id)
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        assertTrue(c.sensitive)
        assertTrue("the call's payload", isZeroFilled(c.payload))
        assertTrue("the reply", isZeroFilled(reply))
        bridge!!.shutdown()
        val late = byteArrayOf(3, 3)
        host.emit(3, late)
        assertTrue("after shutdown too", isZeroFilled(late))
    }

    @Test
    fun deliverSoonPostsOneDeliveryAndNoneOnceShut() {
        val posted = LinkedBlockingQueue<Runnable>()
        val b = PluginBridge.start(
            listOf(TestPlugin("framebind.k", native.log)),
            Executor { posted += it },
            { background },
            platform,
        ) {
            native
        }!!
        bridge = b
        b.deliverSoon()
        b.deliverSoon()
        assertEquals("coalesced", 1, posted.size)
        posted.poll()!!.run()
        assertEquals(1, native.delivers.get())
        assertEquals(1, platform.delivered.get())
        b.deliverSoon()
        assertEquals("a new one once the first ran", 1, posted.size)
        b.shutdown()
        posted.poll()!!.run()
        assertEquals("skipped once shut", 1, native.delivers.get())
        b.deliverSoon()
        assertTrue(posted.isEmpty())
    }

    @Test
    fun aZeroedHandleNeverReachesNativeCode() {
        // No native library on the JVM: any call into RustBridge would throw.
        val n = JniRustPluginQueue(0L) { 0L }
        assertNull(n.wait())
        assertFalse(n.reply(1, 0, 0, null, byteArrayOf(1)))
        assertFalse(n.event("framebind.x", 1, byteArrayOf(1)))
        assertFalse(n.deliver())
        n.close()
        n.release()
    }

    @Test
    fun aNegativeLimitFailsAtStartUp() {
        try {
            PluginBridge.start(
                listOf(TestPlugin("framebind.bad", native.log, maxMessage = -1)),
                direct,
                { background },
                platform,
            ) {
                native
            }
            fail("started")
        } catch (e: IllegalStateException) {
            // expected
        }
    }
}
