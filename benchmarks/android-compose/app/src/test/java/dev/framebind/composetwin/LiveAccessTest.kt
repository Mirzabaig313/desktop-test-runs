package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveAccessTest {
    private class Reads(val enabled: Boolean = true, val promoted: Boolean = true) :
        LiveNotifications {
        val calls = mutableListOf<String>()

        override fun areEnabled(): Boolean = enabled.also { calls += "areEnabled" }

        override fun canPostPromoted(): Boolean = promoted.also { calls += "canPostPromoted" }

        override fun ensureChannel() = error("not a read of the access line")

        override fun channelIsOff(): Boolean = error("not a read of the access line")

        override fun active(): List<ActiveLive> = error("not a read of the access line")

        override fun post(id: Int, plan: LivePlan) = error("not a read of the access line")

        override fun cancel(id: Int) = error("not a read of the access line")

        override fun cancelAll() = error("not a read of the access line")
    }

    @Test
    fun api36GrantedReadsBothAnswers() {
        val reads = Reads()
        val access = LiveAccess.read(reads, 36, granted = true)
        assertEquals(listOf("areEnabled", "canPostPromoted"), reads.calls)
        assertTrue(access.notificationsOn)
        assertEquals(PromotionAccess.ALLOWED, access.promotion)
    }

    @Test
    fun api36DeniedStillReadsPromotion() {
        val reads = Reads()
        val access = LiveAccess.read(reads, 36, granted = false)
        assertEquals(listOf("canPostPromoted"), reads.calls)
        assertFalse(access.notificationsOn)
    }

    @Test
    fun api35GrantedReadsOnlyTheNotificationSetting() {
        val reads = Reads()
        val access = LiveAccess.read(reads, 35, granted = true)
        assertEquals(listOf("areEnabled"), reads.calls)
        assertEquals(PromotionAccess.UNSUPPORTED, access.promotion)
    }

    @Test
    fun api35DeniedReadsNothing() {
        val reads = Reads()
        LiveAccess.read(reads, 35, granted = false)
        assertEquals(emptyList<String>(), reads.calls)
    }

    @Test
    fun theAppSettingDecidesWhenGranted() {
        val access = LiveAccess.read(Reads(enabled = false), 36, granted = true)
        assertFalse(access.notificationsOn)
    }

    @Test
    fun aUserWhoDisallowedPromotionIsNotAllowed() {
        val access = LiveAccess.read(Reads(promoted = false), 36, granted = true)
        assertEquals(PromotionAccess.NOT_ALLOWED, access.promotion)
    }
}
