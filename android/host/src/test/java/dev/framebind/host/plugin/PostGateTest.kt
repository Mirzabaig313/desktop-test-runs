package dev.framebind.host.plugin

import java.util.Random
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Every post of the process, spaced so that Android drops none of them. */
class PostGateTest {
    /** A plugin's notifications on Android's service, as `TaggedNotifications` posts them. */
    private class Tag(app: FakeNotifyingApp, lagMs: Long, gate: PostGate) : OwnNotifications {
        val service = FakeNotificationService<String>(lagMs = lagMs, app = app)
        val manager = service.Manager()
        val removals = NotificationRemovals(this, turnWaitMs = 0, gate = gate)

        override fun canceller(): (Int) -> Unit {
            val fresh = service.Manager()
            return { id ->
                fresh.cancel(id)
                manager.cancel(id)
            }
        }

        override fun held() = service.listed

        override fun hasRoomFor(id: Int) = id in service.listed || service.app.hasRoom()

        fun show(id: Int, text: String, ended: () -> Unit = {}) =
            removals.post(id, post = { manager.notify(id, text); true }) { ended() }
    }

    private class Post(val name: String, val log: MutableList<String>) : GatedPost {
        var isOver = false
        var isPosted = true
        var waited = -1L
        var during: () -> Unit = {}

        override fun isMoot() = isOver

        override fun post(waitedMs: Long): Boolean {
            waited = waitedMs
            during()
            if (isOver) return false
            log += name
            return isPosted
        }

        override fun ended() {
            log += "$name ended"
        }
    }

    private val app = FakeNotifyingApp()
    private val test = TestGate(app)
    private val log = ArrayList<String>()

    private fun post(name: String) = Post(name, log)

    /** Posts until the gate lets none through at once. */
    private fun fill(): Int {
        var passed = 0
        while (test.threads == 0 && passed < 40) {
            test.gate.enter(post("fill"))
            passed++
        }
        test.run()
        log.clear()
        test.sleeps.clear()
        return passed - 1
    }

    /**
     * Four live updates that change as fast as their Rust half lets them, with a pause now and then
     * so that they bunch, and a notification beside them, for a minute and [phaseMs] apart. Returns
     * the longest that the notification waited, in ms.
     */
    private fun busy(app: FakeNotifyingApp, lagMs: Long, phaseMs: Long, isGated: Boolean): Long {
        val gates = TestGate(app)
        val live = Tag(app, lagMs, gates.gate)
        val notices = Tag(app, lagMs, gates.gate)
        val next = LongArray(5) { app.nowMs + it * phaseMs }
        val texts = IntArray(5)
        val waiting = BooleanArray(5)
        var longest = 0L
        val random = Random(phaseMs + lagMs)
        val end = app.nowMs + 60_000
        val shows = {
            for (id in 0..4) {
                if (waiting[id] || app.nowMs < next[id] || app.nowMs > end) continue
                val tag = if (id == 4) notices else live
                val asked = app.nowMs
                val answer = {
                    waiting[id] = false
                    val pause = if (random.nextInt(4) == 0) random.nextInt(1_500) else 0
                    next[id] = app.nowMs + pause + if (id == 4) 1_250 else 1_000
                    if (id == 4) longest = maxOf(longest, app.nowMs - asked)
                }
                waiting[id] = true
                val text = "text ${++texts[id]}"
                if (isGated) {
                    tag.show(id, text, answer)
                } else {
                    tag.manager.notify(id, text)
                    answer()
                }
            }
        }
        // They go on while the gate's thread waits.
        gates.eachMs = shows
        while (app.nowMs < end) {
            app.advance(1)
            shows()
            gates.run()
        }
        app.advance(2_000)
        for (id in 0..4) {
            val shown = (if (id == 4) notices else live).service.onScreen[id]
            if (isGated) assertEquals("lag $lagMs phase $phaseMs", "text ${texts[id]}", shown)
        }
        return longest
    }

    @Test
    fun noUpdateIsLostBesideFourLiveOnes() {
        var longest = 0L
        for (isOld in listOf(false, true)) {
            for (lagMs in listOf(1L, 60, 200)) {
                for (phaseMs in listOf(0L, 7, 90, 130, 200, 250)) {
                    val app = FakeNotifyingApp(countsWhenPosted = isOld)
                    longest = maxOf(longest, busy(app, lagMs, phaseMs, isGated = true))
                    assertEquals("old=$isOld lag=$lagMs phase=$phaseMs", 0, app.shed)
                }
            }
        }
        assertTrue("a notification waited $longest ms", longest in 1..500)
    }

    /** The most a notification waits: one that comes right behind a post and four live updates. */
    @Test
    fun theLongestWaitBesideFourLiveOnes() {
        fill()
        for (id in 1..4) test.gate.enter(post("live $id"))
        val notice = post("notice")
        test.gate.enter(notice)
        test.run()
        assertEquals(5 * PostGate.MIN_GAP_MS, notice.waited)
    }

    /** What the gate is for: the phone here does drop them without one. */
    @Test
    fun withoutTheGateUpdatesAreLost() {
        val app = FakeNotifyingApp()
        busy(app, lagMs = 1, phaseMs = 90, isGated = false)
        assertTrue(app.shed > 0)
    }

    @Test
    fun theFirstPostGoesAtOnceOnTheCallersThread() {
        test.gate.enter(post("a"))
        assertEquals(listOf("a", "a ended"), log)
        assertEquals(0, test.threads)
    }

    @Test
    fun aBurstPassesAfterALull() {
        assertTrue("some pass at once", fill() >= 7)
        app.advance(10_000)
        repeat(7) { test.gate.enter(post("$it")) }
        assertEquals("no thread for them", 1, test.threads)
    }

    /** After a lull many pass at once, and none of them may take the estimate over the limit. */
    @Test
    fun noUpdateOfABurstIsLost() {
        for (isOld in listOf(false, true)) for (lullMs in listOf(300L, 1_000, 10_000, 3_600_000)) {
            val app = FakeNotifyingApp(countsWhenPosted = isOld)
            val gates = TestGate(app, isInline = true)
            val tag = Tag(app, lagMs = 1, gate = gates.gate)
            repeat(20) { round ->
                app.advance(lullMs)
                for (id in 0..29) tag.show(id % 3, "$round $id")
            }
            app.advance(1_000)
            assertEquals("old=$isOld lull=$lullMs", 0, app.shed)
            assertEquals("19 29", tag.service.onScreen[2])
        }
    }

    @Test
    fun oneThatWaitsIsPostedInItsTurn() {
        fill()
        val first = post("a")
        test.gate.enter(first)
        test.gate.enter(post("b"))
        assertTrue("the caller goes on", log.isEmpty())
        test.run()
        assertEquals(listOf("a", "a ended", "b", "b ended"), log)
        assertEquals("one thread for both", 2, test.threads)
        assertTrue("${test.sleeps}", test.sleeps.all { it <= PostGate.MIN_GAP_MS })
        assertEquals(test.sleeps.first(), first.waited)
    }

    @Test
    fun whatIsMootTakesNoPlaceAndNoWait() {
        fill()
        test.gate.enter(post("a"))
        val moot = post("b").apply { isOver = true }
        test.gate.enter(moot)
        test.afterSleep = { assertEquals(listOf("b ended"), log) }
        test.run()
        assertEquals(listOf("b ended", "a", "a ended"), log)
        assertEquals(1, test.sleeps.size)
    }

    @Test
    fun oneThatPostedNothingTakesNoPlace() {
        fill()
        app.advance(PostGate.MIN_GAP_MS)
        repeat(5) { test.gate.enter(post("a").apply { isPosted = false }) }
        assertEquals(1, test.threads)
        assertEquals(10, log.size)
    }

    @Test
    fun oneThatThrowsHoldsUpNoOther() {
        fill()
        val bad = post("a").apply { during = { throw SecurityException("no") } }
        test.gate.enter(bad)
        test.gate.enter(post("b"))
        assertThrows(SecurityException::class.java, test::run)
        test.run()
        assertEquals(listOf("b", "b ended"), log)
    }

    /** It may have reached Android before it threw. */
    @Test
    fun oneThatThrewTakesAPlace() {
        fill()
        app.advance(PostGate.MIN_GAP_MS)
        val bad = post("a").apply { during = { throw SecurityException("no") } }
        assertThrows(SecurityException::class.java) { test.gate.enter(bad) }
        test.gate.enter(post("b"))
        assertTrue("it waits", log.isEmpty())
        test.run()
        assertEquals(listOf(PostGate.MIN_GAP_MS), test.sleeps)
    }

    @Test
    fun aThreadThatDoesNotStartHoldsNothingUp() {
        val time = object : GateTime {
            override fun nowMs() = app.nowMs
            override fun sleep(ms: Long) = app.advance(ms)
        }
        var starts = 0
        val gate = PostGate(time, app.nowMs) { work ->
            if (starts++ == 0) throw OutOfMemoryError("no thread")
            work()
        }
        assertThrows(OutOfMemoryError::class.java) { gate.enter(post("a")) }
        app.advance(60_000)
        gate.enter(post("b"))
        assertEquals("in their order", listOf("a", "a ended", "b", "b ended"), log)
    }

    @Test
    fun tooManyThatWaitAreRefused() {
        fill()
        repeat(PostGate.MAX_WAITING_POSTS) { test.gate.enter(post("a")) }
        assertThrows(IllegalStateException::class.java) { test.gate.enter(post("b")) }
        test.run()
        assertFalse("b" in log)
        test.gate.enter(post("c"))
    }

    /** The service still counts what an earlier process posted. */
    @Test
    fun aNewProcessWaitsAsIfTheLastOneWasBusy() {
        val time = object : GateTime {
            override fun nowMs() = app.nowMs
            override fun sleep(ms: Long) = app.advance(ms)
        }
        val started = app.nowMs
        val waits = ArrayList<() -> Unit>()
        val gate = PostGate(time, started) { waits += it }
        gate.enter(post("a"))
        waits.single()()
        assertEquals(started + PostGate.MIN_GAP_MS, app.nowMs)
    }

    @Test
    fun onePostAtATimeAndNoThreadAtRest() {
        val hangs = CountDownLatch(1)
        val letGo = CountDownLatch(1)
        val first = post("a").apply {
            during = {
                hangs.countDown()
                letGo.await(10, TimeUnit.SECONDS)
            }
        }
        val caller = thread { test.gate.enter(first) }
        assertTrue(hangs.await(10, TimeUnit.SECONDS))
        test.gate.enter(post("b"))
        assertEquals("the one at work goes on with it", 0, test.threads)
        letGo.countDown()
        caller.join(10_000)
        assertEquals(1, test.threads)
        test.run()
        assertEquals(listOf("a", "a ended", "b", "b ended"), log)
    }

    /** The real one: its thread is there only while something waits. */
    @Test
    fun theThreadEndsWithTheLastPost() {
        val time = object : GateTime {
            override fun nowMs() = System.nanoTime() / 1_000_000
            override fun sleep(ms: Long) = Thread.sleep(ms)
        }
        val gate = PostGate(time, time.nowMs())
        val ended = CountDownLatch(1)
        var by: Thread? = null
        gate.enter(object : GatedPost {
            override fun isMoot() = false
            override fun post(waitedMs: Long) = true.also { by = Thread.currentThread() }
            override fun ended() = ended.countDown()
        })
        assertTrue(ended.await(10, TimeUnit.SECONDS))
        assertEquals(PostGate.THREAD_NAME, by!!.name)
        assertTrue(by!!.isDaemon)
        by!!.join(10_000)
        assertFalse(by!!.isAlive)
    }

    // The posts of a plugin's removals, which overtake what waits.

    private val tag = Tag(app, lagMs = 0, gate = test.gate)

    @Test
    fun aRemovalOvertakesWhatWaits() {
        fill()
        var ends = 0
        tag.show(1, "one") { ends++ }
        tag.removals.owe(listOf(1))
        tag.removals.settle(listOf(1))
        test.run()
        assertTrue(tag.service.onScreen.isEmpty())
        assertEquals("it ends all the same", 1, ends)
        assertTrue("and waited for nothing", test.sleeps.isEmpty())
        assertFalse(tag.removals.isOwed())
        assertEquals("its texts are let go", 0, tag.removals.postsUnderWay)
    }

    @Test
    fun aShowAfterTheRemovalIsPosted() {
        fill()
        tag.show(1, "old")
        tag.removals.owe(listOf(1))
        tag.removals.settle(listOf(1))
        tag.show(1, "new")
        test.run()
        assertEquals(mapOf(1 to "new"), tag.service.onScreen)
        assertFalse(tag.removals.isOwed())
    }

    @Test
    fun noTurnIsHeldOverTheWait() {
        fill()
        tag.show(1, "one")
        tag.removals.inTurn(1) {}
        test.afterSleep = { tag.removals.inTurn(1) {} }
        test.run()
        assertEquals(setOf(1), tag.service.onScreen.keys)
    }

    @Test
    fun whoIsOverPostsNothing() {
        tag.service.seed(1, "newer")
        var failure: RuntimeException? = SecurityException("not told")
        val post = { _: Long -> tag.manager.notify(1, "old").let { true } }
        tag.removals.post(1, { true }, post = post) { failure = it }
        assertNull(failure)
        assertEquals(mapOf(1 to "newer"), tag.service.onScreen)
        assertFalse(tag.removals.isOwed())
    }

    /** What ended during its post is owed, and a newer one that waits is left alone. */
    @Test
    fun anEndDuringThePostTakesOnlyItsOwn() {
        var isOver = false
        tag.removals.post(1, { isOver }, post = {
            tag.manager.notify(1, "old")
            isOver = true
            tag.show(1, "new")
            true
        }) { tag.removals.settle(listOf(1)) }
        test.run()
        assertEquals(mapOf(1 to "new"), tag.service.onScreen)
        assertFalse(tag.removals.isOwed())
    }

    @Test
    fun aFailedPostIsToldAndPaysNothing() {
        tag.removals.owe(listOf(1))
        var failure: RuntimeException? = null
        tag.removals.post(1, post = { throw SecurityException("no") }) { failure = it }
        assertTrue(failure is SecurityException)
        assertTrue(tag.removals.owes(1))
    }
}
