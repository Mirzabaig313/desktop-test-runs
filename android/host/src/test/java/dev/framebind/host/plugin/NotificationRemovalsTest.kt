package dev.framebind.host.plugin

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** A removal is owed until the system's list is without the notification. */
class NotificationRemovalsTest {
    private class Phone : OwnNotifications {
        val held = sortedSetOf(1, 2, 3)
        val cancelled = ArrayList<Int>()
        var duringCancel: (Int) -> Unit = {}

        /** How many removals took a canceller of their own. */
        var cancellers = 0

        override fun canceller(): (Int) -> Unit {
            cancellers++
            return { id ->
                duringCancel(id)
                cancelled += id
                held -= id
            }
        }

        override fun held(): Set<Int> = held.toSet()

        override fun hasRoomFor(id: Int) = true
    }

    private val phone = Phone()
    private val gate = TestGate(FakeNotifyingApp(), isInline = true).gate
    private val removals = NotificationRemovals(phone, turnWaitMs = 0, gate = gate)

    /** Puts another one in the place of what [id] has. */
    private fun replace(id: Int, during: () -> Unit = {}) =
        removals.post(id, post = { during(); true }) { failure -> failure?.let { throw it } }

    @Test
    fun nothingIsCancelledUnlessOwed() {
        removals.settle(listOf(1, 2))
        assertTrue(phone.cancelled.isEmpty())
        removals.owe(listOf(1, 2))
        removals.settle(listOf(2))
        assertEquals(listOf(2), phone.cancelled)
        assertEquals(listOf(1), removals.owed())
        assertTrue(removals.owes(1) && !removals.owes(2))
    }

    @Test
    fun aCancelThatReturnedIsPaid() {
        removals.owe(listOf(1, 2, 3))
        removals.settle(listOf(1, 2, 3))
        assertFalse(removals.isOwed())
        assertEquals("one canceller for one removal", 1, phone.cancellers)
        removals.owe(listOf(1))
        removals.settle(listOf(1))
        assertEquals("and a new one for the next", 2, phone.cancellers)
    }

    @Test
    fun nothingOwedTakesNoCanceller() {
        removals.settle(listOf(1))
        removals.cancelOwed()
        assertEquals(0, phone.cancellers)
    }

    /** The client's throttle and the service's lag together: no look at the list can tell. */
    @Test
    fun everyCancelReachesTheService() {
        for (lagMs in listOf(0L, 20, 100)) {
            val service = FakeNotificationService<String>(isThrottled = true, lagMs)
            val posts = service.Manager()
            val removals = NotificationRemovals(object : OwnNotifications {
                override fun canceller(): (Int) -> Unit {
                    val fresh = service.Manager()
                    return { id -> fresh.cancel(id) }
                }

                override fun held() = service.listed

                override fun hasRoomFor(id: Int) = true
            }, gate = gate)
            val all = (0..23).toList()
            repeat(5) {
                posts.notify(1, "text")
                removals.owe(all)
                removals.settle(all)
                assertFalse(removals.isOwed())
            }
            service.advance(lagMs)
            assertEquals("lag $lagMs", emptyMap<Int, String>(), service.onScreen)
        }
    }

    @Test
    fun oneThatWasReplacedMeanwhileIsNotCancelled() {
        removals.owe(listOf(1, 2))
        phone.duringCancel = { if (it == 1) replace(2) }
        removals.cancelOwed()
        assertEquals(listOf(1), phone.cancelled)
        assertFalse(removals.isOwed())
    }

    @Test
    fun aHungPostsOlderCopyIsCancelledAtTheDetach() {
        removals.owe(listOf(1))
        removals.inTurn(1) { removals.cancelOwed() }
        assertEquals(listOf(1), phone.cancelled)
        assertTrue("that thread may be in a post", removals.owes(1))
    }

    @Test
    fun aThrowStopsNoOtherAndIsThrownLast() {
        phone.duringCancel = { if (it == 1) throw SecurityException("no") }
        removals.owe(listOf(1, 2, 3))
        assertThrows(SecurityException::class.java) { removals.settle(listOf(1, 2, 3)) }
        assertEquals(listOf(1), removals.owed())
        assertThrows(SecurityException::class.java) { removals.cancelOwed() }
        phone.duringCancel = {}
        removals.cancelOwed()
        assertTrue(phone.held.isEmpty())
        assertFalse(removals.isOwed())
    }

    @Test
    fun aReplacedOneIsLeftAlone() {
        removals.owe(listOf(1))
        replace(1)
        assertFalse(removals.isOwed())
        removals.owe(listOf(1))
        replace(1) { removals.owe(listOf(1)) }
        assertTrue("owed during the post", removals.owes(1))
    }

    @Test
    fun aPostThatThrowsPaysNothing() {
        removals.owe(listOf(1))
        assertThrows(SecurityException::class.java) {
            replace(1) { throw SecurityException("no") }
        }
        assertTrue(removals.owes(1))
        removals.inTurn(1) { }
    }

    @Test
    fun aNewerDebtOutlivesAnOlderProof() {
        removals.owe(listOf(1))
        phone.duringCancel = { removals.owe(listOf(1)) }
        removals.settle(listOf(1))
        assertTrue(removals.owes(1))
    }

    @Test
    fun theStepsRunAroundTheCancels() {
        val steps = ArrayList<String>()
        phone.duringCancel = { steps += "cancel $it" }
        removals.owe(listOf(1, 2))
        removals.settle(listOf(1, 2), { steps += "before $it" }, { steps += "end" })
        assertEquals(listOf("before 1", "cancel 1", "before 2", "cancel 2", "end"), steps)
    }

    @Test
    fun aStepThatThrowsStopsNoCancel() {
        removals.owe(listOf(1, 2))
        val refuse = { _: Int -> throw SecurityException("no") }
        assertThrows(SecurityException::class.java) { removals.settle(listOf(1, 2), refuse) }
        assertFalse(removals.isOwed())
    }

    @Test
    fun oneThatHangsHoldsUpOnlyItsId() {
        val hangs = CountDownLatch(1)
        val letGo = CountDownLatch(1)
        phone.duringCancel = {
            if (it == 1) {
                hangs.countDown()
                letGo.await(10, TimeUnit.SECONDS)
            }
        }
        removals.owe(listOf(1, 2, 3))
        val hung = thread { removals.settle(listOf(1)) }
        assertTrue(hangs.await(10, TimeUnit.SECONDS))
        assertThrows(IllegalStateException::class.java) { removals.settle(listOf(1, 2, 3)) }
        assertEquals(setOf(1), phone.held())
        assertThrows(IllegalStateException::class.java) { removals.inTurn(1) {} }
        letGo.countDown()
        hung.join(10_000)
        assertFalse(removals.isOwed())
    }
}
