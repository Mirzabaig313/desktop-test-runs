package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.WireVectors.hexText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The way of a tap: two checked numbers, the newest one kept, each told once. */
class TapsTest {
    private fun Rig.told(): List<String> = host.events.map {
        assertEquals(1, it.event)
        assertTrue("Rust listens", it.whileListening)
        hexText(it.payload)
    }

    @Test
    fun aTapIsTwoNumbersInRange() {
        assertEquals(Tap(0, 0), Tap.of(0, 0))
        assertEquals(Tap(23, 4_294_967_295), Tap.of(23, 4_294_967_295))
    }

    @Test
    fun aTapWithAnIdPast23TellsNothing() {
        for (id in listOf(24, -1, Int.MAX_VALUE, Int.MIN_VALUE)) assertNull(Tap.of(id, 0))
    }

    @Test
    fun aTapWithABadPlaceTellsNothing() {
        for (place in listOf(-1L, 4_294_967_296, Long.MAX_VALUE, Long.MIN_VALUE)) {
            assertNull(Tap.of(0, place))
        }
    }

    @Test
    fun aTapBeforeTheListenerIsSentOnce() {
        val rig = Rig().attach()
        rig.taps.tell(Tap(3, 258))
        assertTrue(rig.host.events.isEmpty())
        rig.host.listen(rig.plugin)
        assertEquals(listOf("010300000002010000"), rig.told())
        rig.host.unlisten(rig.plugin)
        rig.host.listen(rig.plugin)
        assertEquals(1, rig.host.events.size)
    }

    @Test
    fun aTapThatStartedTheAppIsKept() {
        // The tap comes before there is a plugin.
        val rig = Rig()
        rig.taps.tell(Tap(1, 2))
        rig.attach()
        rig.host.listen(rig.plugin)
        assertEquals(1, rig.host.events.size)
    }

    @Test
    fun onlyTheNewestTapIsKept() {
        val rig = Rig().attach()
        rig.taps.tell(Tap(1, 1))
        rig.taps.tell(Tap(2, 2))
        rig.host.listen(rig.plugin)
        assertEquals(listOf("010200000002000000"), rig.told())
    }

    @Test
    fun eachTapReachesTheListener() {
        val rig = Rig().attach()
        rig.host.listen(rig.plugin)
        rig.taps.tell(Tap(1, 1))
        rig.taps.tell(Tap(1, 1))
        assertEquals(2, rig.told().size)
    }

    @Test
    fun aTapWaitsAgainAfterTheUnlisten() {
        val rig = Rig().attach()
        rig.host.listen(rig.plugin)
        rig.host.unlisten(rig.plugin)
        rig.taps.tell(Tap(5, 5))
        assertTrue(rig.host.events.isEmpty())
        rig.host.listen(rig.plugin)
        assertEquals(1, rig.told().size)
    }

    @Test
    fun aTapWaitsForTheNextActivity() {
        val rig = Rig().attach()
        rig.host.listen(rig.plugin)
        rig.plugin.onDetach()
        rig.taps.tell(Tap(5, 5))
        assertTrue(rig.host.events.isEmpty())
        val next = rig.again()
        next.host.listen(next.plugin)
        assertEquals(1, next.told().size)
    }

    @Test
    fun anEndedActivityStopsNoNewerListener() {
        val rig = Rig().attach()
        rig.host.listen(rig.plugin)
        val next = rig.again()
        next.host.listen(next.plugin)
        rig.plugin.onDetach()
        rig.taps.tell(Tap(5, 5))
        assertEquals(1, next.told().size)
        assertTrue(rig.host.events.isEmpty())
    }

    @Test
    fun aTapDuringATapComesAfterIt() {
        val taps = PendingTap()
        val told = ArrayList<Tap>()
        taps.listen {
            if (told.isEmpty()) {
                told += it
                taps.tell(Tap(2, 0))
                taps.tell(Tap(3, 0))
                assertEquals("none is told inside another", 1, told.size)
            } else {
                told += it
            }
            true
        }
        taps.tell(Tap(1, 0))
        assertEquals(listOf(Tap(1, 0), Tap(3, 0)), told)
    }

    @Test
    fun aTapAsTheAppStopsListeningIsKept() {
        val rig = Rig().attach()
        rig.host.listen(rig.plugin)
        // Rust's last listener has left, and the plugin does not know yet.
        rig.host.leave()
        rig.taps.tell(Tap(5, 5))
        assertEquals(listOf(false), rig.host.events.map { it.whileListening })
        rig.host.events.clear()
        rig.host.unlisten(rig.plugin)
        rig.host.listen(rig.plugin)
        assertEquals(listOf("010500000005000000"), rig.told())
    }

    @Test
    fun aNewerTapTakesTheKeptOnesPlace() {
        val taps = PendingTap()
        taps.listen {
            taps.tell(Tap(2, 0))
            false
        }
        taps.tell(Tap(1, 0))
        val told = ArrayList<Tap>()
        taps.listen { told.add(it) }
        assertEquals(listOf(Tap(2, 0)), told)
    }
}
