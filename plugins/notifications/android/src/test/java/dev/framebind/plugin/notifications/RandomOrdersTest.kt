package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.FakeNotificationService
import java.util.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/**
 * Random operations, with and without the client's throttle, with lag, failures and gated posts.
 * After the last clear nothing is left.
 */
class RandomOrdersTest {
    private class Run(
        isThrottled: Boolean,
        lagMs: Long,
        val fails: Boolean,
        val waits: Boolean,
        seed: Long,
    ) {
        val random = Random(seed)
        val name = "throttled=$isThrottled lag=$lagMs fails=$fails waits=$waits seed=$seed"
        val service = FakeNotificationService<PostPlan>(isThrottled, lagMs)
        val phone = FakePhone(service)
        var rig = Rig(phone, isGateInline = !waits).attach()
        val inHand = ArrayList<FakeAlarm>()

        val expected = HashMap<Int, String>()
        var step = 0

        init {
            if (fails) {
                val maybe = { _: Int ->
                    if (random.nextInt(4) == 0) throw SecurityException("no")
                }
                phone.duringPost = maybe
                phone.duringCancel = maybe
                phone.duringAlarmCancel = maybe
                phone.duringAlarmSet = maybe
            }
        }

        private fun id() = random.nextInt(4)

        fun one() {
            step++
            if (random.nextInt(3) == 0) rig.gate.run()
            when (random.nextInt(14)) {
                0, 1, 2 -> show(id())
                3, 4 -> rig.schedule(id(), notice("s$step"))
                5 -> id().let {
                    rig.remove(it)
                    expected.remove(it)
                }
                6 -> {
                    rig.clear()
                    expected.clear()
                }
                7 -> phone.alarmIds().randomOrNull()?.let { inHand += phone.due(it) }
                8 -> if (inHand.isNotEmpty()) fire(inHand.removeAt(random.nextInt(inHand.size)))
                9 -> service.snooze(id())
                10 -> service.wake(id())
                11 -> rig.timer.runDue()
                12 -> nextActivity()
                else -> service.advance(random.nextInt(200).toLong())
            }
        }

        private fun Set<Int>.randomOrNull() =
            if (isEmpty()) null else sorted()[random.nextInt(size)]

        private fun show(id: Int) {
            rig.show(id, notice("n$step"))
            expected[id] = "n$step"
            // The Rust half's pacing.
            if (!waits) service.advance(1_250)
        }

        private fun fire(alarm: FakeAlarm) {
            if (!waits) service.advance(1_250)
            val before = phone.log.size
            rig.fire(alarm)
            val request = NoticeRequests.readShow(alarm.message.copyOf())
            if ("post ${request.id}" in phone.log.drop(before)) {
                expected[request.id] = request.notice.title
            }
        }

        private fun nextActivity() {
            try {
                rig.plugin.onDetach()
            } catch (e: SecurityException) {
                check(fails)
            }
            rig = rig.again()
        }

        fun end() {
            service.advance(1_000)
            // A waiting post is lost with its activity.
            if (!fails && !waits) {
                assertEquals(name, expected.keys, service.onScreen.keys + service.asleep)
                for ((id, plan) in service.onScreen) assertEquals(name, expected[id], plan.title)
            }
            phone.duringPost = {}
            phone.duringCancel = {}
            phone.duringAlarmCancel = {}
            phone.duringAlarmSet = {}
            rig.assertEmptyReply(rig.clear())
            assertFalse(name, rig.notices.isOwed())
            service.advance(1_000)
            inHand.forEach { rig.fire(it) }
            val later = Rig(phone)
            inHand.forEach { later.fire(it) }
            rig.gate.run()
            (0..23).forEach(service::wake)
            rig.timer.runDue()
            service.advance(1_000)
            assertEquals(name, emptySet<Int>(), service.onScreen.keys + phone.alarmIds())
            assertEquals("$name: Android dropped some", 0, service.app.shed)
        }
    }

    @Test
    fun nothingIsLeftAfterTheLastClear() {
        for (isThrottled in listOf(false, true)) {
            for (lagMs in listOf(2L, 20, 100)) {
                for (kind in 0..3) {
                    for (seed in 1L..500) {
                        val run = Run(isThrottled, lagMs, kind % 2 == 1, kind >= 2, seed)
                        repeat(40) { run.one() }
                        run.end()
                    }
                }
            }
        }
    }
}
