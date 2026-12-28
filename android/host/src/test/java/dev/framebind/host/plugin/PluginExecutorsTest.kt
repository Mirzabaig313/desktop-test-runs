package dev.framebind.host.plugin

import java.util.concurrent.AbstractExecutorService
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Delayed
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadFactory
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** Main-thread plugins run through a direct executor, as in [PluginBridgeTest]. */
class PluginExecutorsTest {
    private val direct = Executor { it.run() }
    private val native = FakeNative()
    private val platform = FakePlatform()
    private var bridge: PluginBridge? = null
    private val background = Executors.newSingleThreadExecutor()

    /** Opened in [tearDown], so that a failed test leaves no plugin thread waiting. */
    private val latches = mutableListOf<CountDownLatch>()

    @After
    fun tearDown() {
        for (latch in latches) while (latch.count > 0) latch.countDown()
        bridge?.shutdown()
        background.shutdownNow()
    }

    private fun latch(): CountDownLatch = CountDownLatch(1).also { latches += it }

    private fun start(
        vararg plugins: Plugin,
        backgroundFor: ((Plugin) -> ExecutorService)? = null,
        joinTimeoutMs: Long = 2_000,
        nanoTime: () -> Long = System::nanoTime,
    ): PluginBridge {
        val b = PluginBridge.start(
            plugins.toList(), direct, backgroundFor = backgroundFor, platform = platform,
            joinTimeoutMs = joinTimeoutMs, nanoTime = nanoTime,
        ) { native }
        assertNotNull(b)
        bridge = b
        return b!!
    }

    private fun nextReply(): Reply = native.replies.poll(5, TimeUnit.SECONDS) ?: error("no reply")

    /** Answers at once. Its reply means that the pump has handled everything before. */
    private fun marker() =
        TestPlugin("framebind.marker", native.log).apply { onCallDo = { it.reply() } }

    /** A clock that jumps past the whole budget once the pump thread has ended. */
    private fun clockSpentOncePumpEnds(): () -> Long {
        val pumpThread = AtomicReference<Thread?>()
        native.onWaitNull = { pumpThread.set(Thread.currentThread()) }
        return {
            val t = pumpThread.get()
            if (t != null && !t.isAlive) TimeUnit.SECONDS.toNanos(60) else 0L
        }
    }

    private fun assertAllTerminatedSoon(b: PluginBridge) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        assertTrue(
            "an executor outlived the bridge",
            b.executors.awaitAll(deadline, System::nanoTime),
        )
        assertTrue(b.executors.allTerminated())
    }

    @Test
    fun concurrencyOneRunsCallsOneAtATimeInArrivalOrder() {
        val running = AtomicInteger()
        val order = LinkedBlockingQueue<Long>()
        val overlaps = AtomicInteger()
        val p = TestPlugin("framebind.serial", native.log, runsOnMain = false)
        p.onCallDo = { c ->
            if (running.incrementAndGet() != 1) overlaps.incrementAndGet()
            order += c.id
            running.decrementAndGet()
            c.reply()
        }
        val b = PluginBridge.start(listOf(p), direct, { background }, platform) { native }
        assertNotNull(b)
        bridge = b
        for (id in 1L..3L) native.messages += call(id, "framebind.serial", 0, ByteArray(0))
        for (expected in 1L..3L) assertEquals(expected, nextReply().id)
        assertEquals(listOf(1L, 2L, 3L), order.toList())
        assertEquals("two onCalls of the plugin ran at once", 0, overlaps.get())
    }

    @Test(timeout = 30_000)
    fun theDefaultPoolOfConcurrencyOneQueuesCallsInArrivalOrder() {
        val entered = LinkedBlockingQueue<Long>()
        val release = latch()
        val p = TestPlugin("framebind.serial", native.log, runsOnMain = false)
        p.onCallDo = { c ->
            entered += c.id
            if (c.id == 1L) release.await(5, TimeUnit.SECONDS)
            c.reply()
        }
        val b = start(p, marker(), backgroundFor = null)
        native.messages += call(1, "framebind.serial", 0, ByteArray(0))
        assertEquals(1L, entered.poll(5, TimeUnit.SECONDS))
        native.messages += call(2, "framebind.serial", 0, ByteArray(0))
        native.messages += call(3, "framebind.serial", 0, ByteArray(0))
        native.messages += call(4, "framebind.marker", 0, ByteArray(0))
        assertEquals(4L, nextReply().id)
        // Calls 2 and 3 wait. A second thread would have been made by now.
        assertEquals("a second thread was made", 1, b.executors.largestPoolSize(p))
        assertTrue("a call entered while call 1 ran", entered.isEmpty())
        release.countDown()
        assertEquals(listOf(1L, 2L, 3L), listOf(nextReply().id, nextReply().id, nextReply().id))
        assertEquals(listOf(2L, 3L), listOf(entered.take(), entered.take()))
    }

    @Test(timeout = 30_000)
    fun aBlockedOnCallOfOnePluginDoesNotDelayAnotherPlugin() {
        val entered = CountDownLatch(1)
        val release = latch()
        val a = TestPlugin("framebind.a", native.log, runsOnMain = false)
        a.onCallDo = { c ->
            entered.countDown()
            release.await(5, TimeUnit.SECONDS)
            c.reply()
        }
        val b = TestPlugin("framebind.b", native.log, runsOnMain = false)
        b.onCallDo = { it.reply() }
        start(a, b, backgroundFor = null)
        native.messages += call(1, "framebind.a", 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        native.messages += call(2, "framebind.b", 0, ByteArray(0))
        assertEquals("B is answered while A blocks", 2L, nextReply().id)
        assertEquals("A is still blocked", 1L, release.count)
        release.countDown()
        assertEquals(1L, nextReply().id)
    }

    @Test(timeout = 30_000)
    fun concurrencyTwoRunsTwoCallsAtOnceAndAThirdWaits() {
        val bothEntered = CountDownLatch(2)
        val entered = LinkedBlockingQueue<Long>()
        val releases = mapOf(1L to latch(), 2L to latch(), 3L to latch())
        val running = AtomicInteger()
        val mostRunning = AtomicInteger()
        val p = TestPlugin("framebind.pair", native.log, runsOnMain = false, concurrency = 2)
        p.onCallDo = { c ->
            mostRunning.accumulateAndGet(running.incrementAndGet(), ::maxOf)
            entered += c.id
            bothEntered.countDown()
            releases.getValue(c.id).await(5, TimeUnit.SECONDS)
            running.decrementAndGet()
            c.reply()
        }
        val b = start(p, marker(), backgroundFor = null)
        native.messages += call(1, "framebind.pair", 0, ByteArray(0))
        native.messages += call(2, "framebind.pair", 0, ByteArray(0))
        // A pool that runs one call at a time never lets the second in.
        assertTrue("two calls did not run at once", bothEntered.await(5, TimeUnit.SECONDS))
        native.messages += call(3, "framebind.pair", 0, ByteArray(0))
        native.messages += call(4, "framebind.marker", 0, ByteArray(0))
        assertEquals(4L, nextReply().id)
        // A third thread would have been made before the marker's reply.
        assertEquals("a third thread was made", 2, b.executors.largestPoolSize(p))
        assertEquals(setOf(1L, 2L), setOf(entered.take(), entered.take()))
        assertTrue("call 3 entered before a call ended", entered.isEmpty())
        releases.getValue(1L).countDown()
        assertEquals(1L, nextReply().id)
        assertEquals(3L, entered.poll(5, TimeUnit.SECONDS))
        releases.getValue(2L).countDown()
        releases.getValue(3L).countDown()
        assertEquals(setOf(2L, 3L), setOf(nextReply().id, nextReply().id))
        assertEquals(2, mostRunning.get())
        assertEquals(2, b.executors.largestPoolSize(p))
    }

    @Test
    fun aConcurrencyBelowOneFailsAtStartUp() {
        for (concurrency in listOf(0, -1)) {
            val plugins = listOf(
                TestPlugin("framebind.ok", native.log, runsOnMain = false),
                TestPlugin(
                    "framebind.bad", native.log, runsOnMain = false, concurrency = concurrency,
                ),
            )
            var opened = false
            try {
                PluginBridge.start(plugins, direct, backgroundFor = null, platform = platform) {
                    opened = true
                    native
                }
                fail("started with concurrency $concurrency")
            } catch (e: IllegalStateException) {
                assertEquals("the plugin on framebind.bad has a concurrency below 1", e.message)
            }
            assertFalse("the native side was opened", opened)
            assertTrue("a plugin was attached", plugins.all { it.seen.isEmpty() })
        }
        assertTrue(native.log.isEmpty())
    }

    @Test
    fun backgroundCallsRunOnDaemonThreadsNamedPluginBg() {
        val threads = LinkedBlockingQueue<Thread>()
        val p = TestPlugin("framebind.where", native.log, runsOnMain = false, concurrency = 2)
        p.onCallDo = { c ->
            threads += Thread.currentThread()
            c.reply()
        }
        start(p, backgroundFor = null)
        native.messages += call(1, "framebind.where", 0, ByteArray(0))
        nextReply()
        val t = threads.poll(5, TimeUnit.SECONDS)!!
        assertEquals("plugin-bg", t.name)
        assertTrue("a daemon thread", t.isDaemon)
    }

    @Test(timeout = 10_000)
    fun shutdownWithTwoBusyExecutorsStaysWithinTheBudget() {
        val stuckA = latch()
        val stuckB = latch()
        val a = TestPlugin("framebind.a", native.log, runsOnMain = false)
        a.onCallDo = { stuckA.await(30, TimeUnit.SECONDS) }
        val b = TestPlugin("framebind.b", native.log, runsOnMain = false)
        b.onCallDo = { stuckB.await(30, TimeUnit.SECONDS) }
        val bridge = start(
            a, b, backgroundFor = null, joinTimeoutMs = 60_000, nanoTime = clockSpentOncePumpEnds(),
        )
        native.messages += call(1, "framebind.a", 0, ByteArray(0))
        native.messages += call(2, "framebind.b", 0, ByteArray(0))
        a.calls.poll(5, TimeUnit.SECONDS)!!
        b.calls.poll(5, TimeUnit.SECONDS)!!
        // With a budget for each pool, shutdown would take 60 s.
        bridge.shutdown()
        assertEquals(1L, stuckA.count)
        assertEquals(1L, stuckB.count)
        assertTrue("A detached", native.log.contains("detach:framebind.a"))
        assertTrue("B detached", native.log.contains("detach:framebind.b"))
        assertEquals("the pump ended and nothing was in flight", 1, native.releases.get())
        assertFalse(bridge.executors.allTerminated())
        stuckA.countDown()
        stuckB.countDown()
        // Their threads end once the two onCalls return.
        assertAllTerminatedSoon(bridge)
        assertTrue("the calls were abandoned, not answered", native.replies.isEmpty())
    }

    @Test(timeout = 10_000)
    fun aCallQueuedAtShutdownNeverReachesOnCall() {
        val stuck = latch()
        val p = TestPlugin("framebind.queue", native.log, runsOnMain = false, sensitive = true)
        p.onCallDo = { c -> if (c.id == 1L) stuck.await(30, TimeUnit.SECONDS) }
        val b = start(
            p, marker(), backgroundFor = null, joinTimeoutMs = 60_000,
            nanoTime = clockSpentOncePumpEnds(),
        )
        native.messages += call(1, "framebind.queue", 0, byteArrayOf(1), sensitive = true)
        p.calls.poll(5, TimeUnit.SECONDS)!!
        native.messages += call(2, "framebind.queue", 0, byteArrayOf(2), sensitive = true)
        native.messages += call(3, "framebind.marker", 0, ByteArray(0))
        // Call 2 is in the pool's queue behind call 1.
        assertEquals(3L, nextReply().id)
        b.shutdown()
        stuck.countDown()
        assertAllTerminatedSoon(b)
        assertNull("the queued call reached onCall after shutdown", p.calls.poll())
        assertTrue("Rust answers the queued call; Kotlin sends nothing", native.replies.isEmpty())
    }

    @Test
    fun shutdownTerminatesEveryExecutorWhenIdle() {
        val a = TestPlugin("framebind.a", native.log, runsOnMain = false)
            .apply { onCallDo = { it.reply() } }
        val b = TestPlugin("framebind.b", native.log, runsOnMain = false, concurrency = 3)
            .apply { onCallDo = { it.reply() } }
        val bridge = start(a, b, backgroundFor = null, joinTimeoutMs = 60_000)
        native.messages += call(1, "framebind.a", 0, ByteArray(0))
        native.messages += call(2, "framebind.b", 0, ByteArray(0))
        assertEquals(setOf(1L, 2L), setOf(nextReply().id, nextReply().id))
        bridge.shutdown()
        assertTrue(bridge.executors.allTerminated())
    }

    @Test(timeout = 30_000)
    fun anIdleConcurrencyOnePoolThatRanACallEndsAtShutdown() {
        val p = TestPlugin("framebind.one", native.log, runsOnMain = false)
            .apply { onCallDo = { it.reply() } }
        // Long, since shutdown returns as soon as the pool ends.
        val bridge = start(p, backgroundFor = null, joinTimeoutMs = 60_000)
        native.messages += call(1, "framebind.one", 0, ByteArray(0))
        assertEquals(1L, nextReply().id)
        assertEquals("the pool's thread was made", 1, bridge.executors.largestPoolSize(p))
        // Its thread is parked and still ends with the bridge.
        bridge.shutdown()
        assertTrue(bridge.executors.allTerminated())
    }

    @Test
    fun aPoolOfConcurrencyOneKeepsItsThreadAndALargerOneLetsItsThreadsTimeOut() {
        val one = TestPlugin("framebind.one", native.log, runsOnMain = false)
        val two = TestPlugin("framebind.two", native.log, runsOnMain = false, concurrency = 2)
        val executors = PluginExecutors(listOf(one, two), listOf(1, 2), direct, null)
        try {
            val single = executors.forCalls(one) as ThreadPoolExecutor
            assertFalse(
                "a lone thread that times out lets a later call overtake a queued one",
                single.allowsCoreThreadTimeOut(),
            )
            assertEquals(1, single.corePoolSize)
            assertEquals(1, single.maximumPoolSize)
            val pair = executors.forCalls(two) as ThreadPoolExecutor
            assertTrue(pair.allowsCoreThreadTimeOut())
            assertEquals(2, pair.corePoolSize)
            assertEquals(2, pair.maximumPoolSize)
            assertEquals(IDLE_THREAD_KEEP_ALIVE_MS, pair.getKeepAliveTime(TimeUnit.MILLISECONDS))
            assertEquals(30_000L, IDLE_THREAD_KEEP_ALIVE_MS)
        } finally {
            executors.shutdownAll()
        }
    }

    @Test(timeout = 30_000)
    fun aConcurrencyOnePoolKeepsArrivalOrderWhenItsIdleThreadWouldRetire() {
        val ran = LinkedBlockingQueue<String>()
        val queue = RetiringWorkerQueue(ran)
        // With 1 ms, a thread that may time out ends at once.
        val pool = PluginExecutors.newPool(1, keepAliveMs = 1, queue = queue)
        queue.pool = pool
        try {
            pool.execute { ran += "first" }
            assertEquals("first", ran.poll(5, TimeUnit.SECONDS))
            assertEquals("A arrived first", "A", ran.poll(5, TimeUnit.SECONDS))
            assertEquals("B", ran.poll(5, TimeUnit.SECONDS))
        } finally {
            pool.shutdown()
        }
    }

    @Test
    fun concurrencyIsReadOnceAtStartUp() {
        val reads = AtomicInteger()
        // A second read would throw after open().
        val p = object : TestPlugin("framebind.once", native.log, runsOnMain = false) {
            override val concurrency: Int
                get() = if (reads.incrementAndGet() == 1) 1 else 0
        }
        p.onCallDo = { it.reply() }
        start(p, backgroundFor = null)
        native.messages += call(1, "framebind.once", 0, ByteArray(0))
        assertEquals(1L, nextReply().id)
        assertEquals(1, reads.get())
    }

    @Test
    fun aCallWhosePoolRefusesIsAnsweredHostGone() {
        val refusing = Executors.newSingleThreadExecutor().apply { shutdown() }
        val p = TestPlugin(
            "framebind.refused", native.log, runsOnMain = false, sensitive = true,
        )
        start(p, backgroundFor = { refusing })
        native.messages += call(1, "framebind.refused", 0, byteArrayOf(1, 2), sensitive = true)
        val r = nextReply()
        assertEquals(1L, r.id)
        assertEquals(PluginBridge.REPLY_HOST_GONE, r.status)
        assertNull(r.payload)
        assertTrue("onCall never ran", p.calls.isEmpty())
    }

    /** Records the thread of each hook, as "hook@thread". */
    private open inner class ThreadRecordingPlugin(channel: String, runsOnMain: Boolean = false) :
        TestPlugin(channel, native.log, runsOnMain = runsOnMain) {
        val hookThreads = LinkedBlockingQueue<String>()
        private fun at(hook: String) {
            hookThreads += "$hook@${Thread.currentThread().name}"
        }
        override fun onCancel(callId: Long) {
            at("cancel")
            super.onCancel(callId)
        }
        override fun onListen() {
            at("listen")
            super.onListen()
        }
        override fun onUnlisten() {
            at("unlisten")
            super.onUnlisten()
        }
    }

    private fun TestPlugin.next(): String =
        seen.poll(5, TimeUnit.SECONDS) ?: error("no hook on $channel")

    @Test(timeout = 30_000)
    fun aCancelReachesAPluginWhileItsOnCallBlocks() {
        val entered = CountDownLatch(1)
        val openedByCancel = latch()
        val inOnCall = AtomicBoolean(false)
        val onCancelSaw = LinkedBlockingQueue<String>()
        val returned = LinkedBlockingQueue<Long>()
        val p = object : TestPlugin("framebind.blocked", native.log, runsOnMain = false) {
            override fun onCancel(callId: Long) {
                onCancelSaw +=
                    "id=$callId inOnCall=${inOnCall.get()} on ${Thread.currentThread().name}"
                super.onCancel(callId)
                openedByCancel.countDown()
            }
        }
        p.onCallDo = { c ->
            inOnCall.set(true)
            entered.countDown()
            // A cancel that waited for onCall to return would never open it.
            openedByCancel.await(5, TimeUnit.SECONDS)
            inOnCall.set(false)
            returned += c.id
        }
        start(p, backgroundFor = null)
        native.messages += call(1, "framebind.blocked", 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        native.messages += cancel(1, "framebind.blocked")
        assertEquals("id=1 inOnCall=true on plugin-control", onCancelSaw.poll(5, TimeUnit.SECONDS))
        assertEquals("onCall returned", 1L, returned.poll(5, TimeUnit.SECONDS))
    }

    @Test(timeout = 30_000)
    fun listenAndUnlistenReachABlockedPluginInOrder() {
        val entered = CountDownLatch(1)
        val release = latch()
        val p = TestPlugin("framebind.ticks", native.log, runsOnMain = false)
        p.onCallDo = { c ->
            entered.countDown()
            release.await(5, TimeUnit.SECONDS)
            c.reply()
        }
        val b = start(p, marker(), backgroundFor = null)
        assertEquals("attach", p.next())
        native.messages += call(1, "framebind.ticks", 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        // The three hooks wait in the queue of plugin-control while onCall blocks.
        val held = holdControl(p.host!!)
        native.messages += listen("framebind.ticks")
        native.messages += unlisten("framebind.ticks")
        native.messages += listen("framebind.ticks")
        native.messages += call(2, "framebind.marker", 0, ByteArray(0))
        assertEquals(2L, nextReply().id)
        // The first listen had not started when its unlisten came, so both were dropped.
        assertEquals(1, b.executors.control!!.queue.size)
        held.countDown()
        assertEquals("listen", p.next())
        p.host!!.emit(3, byteArrayOf(3))
        val e = native.events.poll(5, TimeUnit.SECONDS)!!
        assertEquals(3, e.event)
        assertEquals("onCall still blocks", 1L, release.count)
        release.countDown()
        assertEquals(1L, nextReply().id)
    }

    @Test
    fun hooksRunOnTheDaemonThreadNamedPluginControl() {
        val bg = ThreadRecordingPlugin("framebind.bg")
        val onMain = ThreadRecordingPlugin("framebind.main", runsOnMain = true)
        val daemon = LinkedBlockingQueue<Boolean>()
        start(bg, onMain, backgroundFor = null)
        native.messages += listen("framebind.bg")
        // Started before its unlisten arrives, so the two are not merged.
        assertEquals("listen@plugin-control", bg.hookThreads.poll(5, TimeUnit.SECONDS))
        native.messages += cancel(9, "framebind.bg")
        native.messages += unlisten("framebind.bg")
        native.messages += listen("framebind.main")
        val got = List(2) { bg.hookThreads.poll(5, TimeUnit.SECONDS) }
        assertEquals(listOf("cancel@plugin-control", "unlisten@plugin-control"), got)
        // A main-thread plugin's hooks run on the main executor, here the pump thread.
        assertEquals("listen@plugin-pump", onMain.hookThreads.poll(5, TimeUnit.SECONDS))
        bg.host!!.schedule(0) { daemon += Thread.currentThread().isDaemon }
        assertEquals(true, daemon.poll(5, TimeUnit.SECONDS))
    }

    @Test(timeout = 30_000)
    fun aScheduledBlockRunsOnceOnPluginControlAfterItsDelay() {
        val ran = LinkedBlockingQueue<String>()
        val p = TestPlugin("framebind.timer", native.log, runsOnMain = false)
        val bridge = start(p, backgroundFor = null)
        val host = p.host!!
        // Both blocks are queued before the control thread can take either.
        val release = holdControl(host)
        val a = host.schedule(60_000) { ran += "A@${Thread.currentThread().name}" }
        val b = host.schedule(0) { ran += "B@${Thread.currentThread().name}" }
        release.countDown()
        b.get(5, TimeUnit.SECONDS)
        // Ordered by due time and not by submission.
        assertEquals(listOf("B@plugin-control"), ran.toList())
        assertTrue(b.isDone)
        assertFalse(b.isCancelled)
        assertFalse(a.isDone)
        val queued = bridge.executors.control!!.queue.toList()
        assertEquals(1, queued.size)
        val left = (queued.single() as Delayed).getDelay(TimeUnit.MILLISECONDS)
        assertTrue("A's delay has run out: $left ms", left > 0)
    }

    @Test
    fun awaitAllGivesEachExecutorOnlyTheTimeLeft() {
        val clock = AtomicLong(0)
        val timeouts = LinkedBlockingQueue<Long>()
        val pools = List(2) { ClockSpendingExecutor(clock, timeouts) }
        val plugins = List(2) { TestPlugin("framebind.p$it", native.log, runsOnMain = false) }
        val executors =
            PluginExecutors(plugins, listOf(1, 1), direct, { pools[plugins.indexOf(it)] })
        // The control executor never started a thread, so it has already ended.
        executors.shutdownAll()
        assertTrue(executors.awaitAll(10, clock::get))
        // Each pool spends 4 ns of the 10, so the second gets 6.
        assertEquals(setOf(10L, 6L), timeouts.toSet())
        assertEquals(2, timeouts.size)
    }

    @Test(timeout = 30_000)
    fun aScheduledBlockIsDroppedWhenTheBridgeShutsDown() {
        val ran = AtomicBoolean(false)
        val p = TestPlugin("framebind.timer", native.log, runsOnMain = false)
        val bridge = start(p, backgroundFor = null)
        val host = p.host!!
        val pending = host.schedule(60_000) { ran.set(true) }
        bridge.shutdown()
        assertTrue("the scheduled block's future", pending.isDone)
        assertTrue(bridge.executors.allTerminated())
        val late = host.schedule(0) { ran.set(true) }
        assertTrue(late.isCancelled)
        assertTrue(late.isDone)
        assertFalse(ran.get())
    }

    @Test(timeout = 30_000)
    fun aCancelledScheduledBlockNeverRuns() {
        val ran = LinkedBlockingQueue<String>()
        val p = TestPlugin("framebind.timer", native.log, runsOnMain = false)
        val bridge = start(p, backgroundFor = null)
        val host = p.host!!
        // The control thread is held, so a block that is due waits in the queue.
        val held = CountDownLatch(1)
        val release = latch()
        host.schedule(0) {
            held.countDown()
            release.await(5, TimeUnit.SECONDS)
        }
        assertTrue(held.await(5, TimeUnit.SECONDS))
        val first = host.schedule(0) { ran += "first" }
        assertTrue(first.cancel(false))
        assertEquals("a cancelled block left the queue", 0, bridge.executors.control!!.queue.size)
        // Without the drop the first block would have run before this one.
        host.schedule(0) { ran += "second" }
        release.countDown()
        assertEquals("second", ran.poll(5, TimeUnit.SECONDS))
        assertTrue("the cancelled block ran", ran.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aBlockScheduledPastTheKeepAliveStillRuns() {
        val p = TestPlugin("framebind.timer", native.log, runsOnMain = false)
        val executors = PluginExecutors(listOf(p), listOf(1), direct, null, controlKeepAliveMs = 1)
        val control = executors.control!!
        try {
            // The control thread exists, idle, with a keep-alive of 1 ms.
            executors.schedule(0) {}.get(5, TimeUnit.SECONDS)
            val ran = CountDownLatch(1)
            executors.schedule(100) { ran.countDown() }
            assertTrue("a block due after the keep-alive never ran", ran.await(5, TimeUnit.SECONDS))
            // With its queue empty the idle thread ends.
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (control.poolSize > 0) {
                assertTrue("the idle control thread never ended", System.nanoTime() < deadline)
                Thread.yield()
            }
        } finally {
            executors.shutdownAll()
        }
    }

    @Test
    fun shutdownTerminatesTheControlExecutorWhenIdle() {
        val p = TestPlugin("framebind.a", native.log, runsOnMain = false)
        val bridge = start(p, backgroundFor = null, joinTimeoutMs = 60_000)
        native.messages += listen("framebind.a")
        assertEquals("attach", p.next())
        assertEquals("listen", p.next())
        assertEquals("the control thread ran", 1, bridge.executors.control!!.largestPoolSize)
        bridge.shutdown()
        assertTrue(bridge.executors.allTerminated())
    }

    @Test(timeout = 10_000)
    fun shutdownWithAHookQueuedDropsItWithinTheBudget() {
        val entered = CountDownLatch(1)
        val stuck = latch()
        val p = object : TestPlugin("framebind.slow", native.log, runsOnMain = false) {
            override fun onListen() {
                super.onListen()
                entered.countDown()
                stuck.await(30, TimeUnit.SECONDS)
            }
        }
        val bridge = start(
            p, marker(), backgroundFor = null, joinTimeoutMs = 60_000,
            nanoTime = clockSpentOncePumpEnds(),
        )
        assertEquals("attach", p.next())
        native.messages += listen("framebind.slow")
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        native.messages += unlisten("framebind.slow")
        native.messages += call(1, "framebind.marker", 0, ByteArray(0))
        // The unlisten waits behind the stuck onListen.
        assertEquals(1L, nextReply().id)
        // With a budget of its own, the wait for the control thread would take 60 s.
        bridge.shutdown()
        assertTrue("detached", native.log.contains("detach:framebind.slow"))
        assertFalse(bridge.executors.allTerminated())
        stuck.countDown()
        assertAllTerminatedSoon(bridge)
        assertEquals(listOf("listen", "detach"), listOf(p.next(), p.next()))
        assertNull("the queued unlisten ran after shutdown", p.seen.poll())
    }

    @Test(timeout = 30_000)
    fun aThrowingScheduledBlockLeavesTheControlThreadRunning() {
        val ran = LinkedBlockingQueue<String>()
        val p = ThreadRecordingPlugin("framebind.throws")
        start(p, backgroundFor = null)
        val host = p.host!!
        host.schedule(0) { throw IllegalStateException("ignored") }
        host.schedule(-5) { ran += "negative delay@${Thread.currentThread().name}" }
        native.messages += listen("framebind.throws")
        assertEquals("negative delay@plugin-control", ran.poll(5, TimeUnit.SECONDS))
        assertEquals("listen@plugin-control", p.hookThreads.poll(5, TimeUnit.SECONDS))
    }

    /**
     * Gives [b]'s control threads an uncaught-exception handler, and returns what it catches as
     * "thread: error class".
     */
    private fun catchOnControl(b: PluginBridge): LinkedBlockingQueue<String> {
        val control = b.executors.control!!
        val made = control.threadFactory
        val caught = LinkedBlockingQueue<String>()
        control.threadFactory = ThreadFactory { r ->
            made.newThread(r).apply {
                setUncaughtExceptionHandler { t, e ->
                    caught += "${t.name}: ${e.javaClass.simpleName}"
                }
            }
        }
        return caught
    }

    /** Blocks the control thread until the returned latch is opened. */
    private fun holdControl(host: PluginHost): CountDownLatch {
        val held = CountDownLatch(1)
        val release = latch()
        host.schedule(0) {
            held.countDown()
            release.await(5, TimeUnit.SECONDS)
        }
        assertTrue(held.await(5, TimeUnit.SECONDS))
        return release
    }

    @Test(timeout = 30_000)
    fun aVirtualMachineErrorInAHookOnPluginControlReachesTheThreadAndLaterHooksRun() {
        val listens = AtomicInteger()
        val p = object : ThreadRecordingPlugin("framebind.oom") {
            override fun onListen() {
                super.onListen()
                if (listens.incrementAndGet() == 1) throw OutOfMemoryError()
            }
        }
        val b = start(p, marker(), backgroundFor = null)
        val caught = catchOnControl(b)
        val release = holdControl(p.host!!)
        native.messages += listen("framebind.oom")
        // Not an unlisten, which would drop the queued listen.
        native.messages += cancel(9, "framebind.oom")
        native.messages += call(1, "framebind.marker", 0, ByteArray(0))
        // Both hooks wait behind the held block.
        assertEquals(1L, nextReply().id)
        release.countDown()
        assertEquals("plugin-control: OutOfMemoryError", caught.poll(5, TimeUnit.SECONDS))
        // These run on the thread that replaced the dead one.
        val hooks = List(2) { p.hookThreads.poll(5, TimeUnit.SECONDS) }
        assertEquals(listOf("listen@plugin-control", "cancel@plugin-control"), hooks)
        // The listen ran before it threw, so its unlisten is not merged.
        native.messages += unlisten("framebind.oom")
        val after = p.hookThreads.poll(5, TimeUnit.SECONDS)
        assertEquals("a hook after the error", "unlisten@plugin-control", after)
        assertNull(caught.poll())
    }

    @Test(timeout = 30_000)
    fun aVirtualMachineErrorInAScheduledBlockReachesTheThreadAndLaterBlocksRun() {
        val p = ThreadRecordingPlugin("framebind.oom")
        val b = start(p, backgroundFor = null)
        val caught = catchOnControl(b)
        val host = p.host!!
        val ran = LinkedBlockingQueue<String>()
        val release = holdControl(host)
        host.schedule(0) { throw StackOverflowError() }
        host.schedule(0) { ran += "queued behind" }
        // Always due after the error, which waits for the held block.
        host.schedule(100) { ran += "delayed" }
        release.countDown()
        assertEquals("plugin-control: StackOverflowError", caught.poll(5, TimeUnit.SECONDS))
        assertEquals(listOf("queued behind", "delayed"), List(2) { ran.poll(5, TimeUnit.SECONDS) })
        native.messages += listen("framebind.oom")
        assertEquals(
            "a hook after the error",
            "listen@plugin-control",
            p.hookThreads.poll(5, TimeUnit.SECONDS),
        )
        assertNull(caught.poll())
    }

    @Test
    fun theControlExecutorHasOneDelayedThreadThatMayRetire() {
        val bg = TestPlugin("framebind.bg", native.log, runsOnMain = false)
        val onMain = TestPlugin("framebind.main", native.log)
        val executors = PluginExecutors(listOf(bg, onMain), listOf(1, 1), direct, null)
        try {
            val control = executors.control!!
            assertEquals(1, control.corePoolSize)
            assertEquals("no thread before the first task", 0, control.poolSize)
            assertTrue(control.allowsCoreThreadTimeOut())
            assertEquals(IDLE_THREAD_KEEP_ALIVE_MS, control.getKeepAliveTime(TimeUnit.MILLISECONDS))
            assertFalse(control.executeExistingDelayedTasksAfterShutdownPolicy)
            assertTrue(control.removeOnCancelPolicy)
            assertTrue(executors.forHooks(bg) === control)
            assertTrue(
                "a main-thread plugin's hooks stay on main",
                executors.forHooks(onMain) === direct,
            )
        } finally {
            executors.shutdownAll()
        }
        // Made even when all plugins are main-thread ones.
        val mainOnly = PluginExecutors(listOf(onMain), listOf(1), direct, null)
        assertNotNull(mainOnly.control)
        mainOnly.shutdownAll()
        assertNull(PluginExecutors(emptyList(), emptyList(), direct, null).control)
    }
}

/**
 * Plays the race of an idle thread that ends just as two calls arrive. Tasks A and B reach [pool]
 * from inside the pool thread's own queue calls:
 * - A thread that may time out polls and gets nothing, then asks [isEmpty] before it ends. A is
 *   queued there. As the thread exits it asks again, and B starts a new thread that runs B before
 *   A.
 * - A thread that never times out waits in [take], where A and B are queued in order.
 */
private class RetiringWorkerQueue(
    private val ran: LinkedBlockingQueue<String>,
) : LinkedBlockingQueue<Runnable>() {
    lateinit var pool: Executor

    /** How many of A and B were sent. Pool threads only. */
    @Volatile private var sent = 0

    private fun onPoolThread() = Thread.currentThread().name == "plugin-bg"

    private fun send(name: String) = pool.execute { ran += name }

    override fun isEmpty(): Boolean {
        val empty = super.isEmpty()
        if (onPoolThread()) {
            when (sent) {
                0 -> { sent = 1; send("A") }
                1 -> { sent = 2; send("B") }
            }
        }
        return if (sent == 2) super.isEmpty() else empty
    }

    override fun take(): Runnable {
        if (onPoolThread() && sent == 0) {
            sent = 2
            send("A")
            send("B")
        }
        return super.take()
    }
}

/**
 * A pool that has already ended. [awaitTermination] records its timeout in ns in [timeouts] and
 * moves [clock] on by 4 ns.
 */
private class ClockSpendingExecutor(
    private val clock: AtomicLong,
    private val timeouts: MutableCollection<Long>,
) : AbstractExecutorService() {
    override fun awaitTermination(timeout: Long, unit: TimeUnit): Boolean {
        timeouts += unit.toNanos(timeout)
        clock.addAndGet(4)
        return true
    }

    override fun shutdown() {}

    override fun shutdownNow(): List<Runnable> = emptyList()

    override fun isShutdown() = true

    override fun isTerminated() = true

    override fun execute(command: Runnable) = throw UnsupportedOperationException("runs nothing")
}
