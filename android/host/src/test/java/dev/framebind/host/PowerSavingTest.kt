package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Test

class PowerSavingTest {
    @Test
    fun eitherInputAsksToUseLess() {
        assertEquals(false, PowerSaving.combine(powerSaveMode = false, lowRamDevice = false))
        assertEquals(true, PowerSaving.combine(powerSaveMode = true, lowRamDevice = false))
        assertEquals(true, PowerSaving.combine(powerSaveMode = false, lowRamDevice = true))
        assertEquals(true, PowerSaving.combine(powerSaveMode = true, lowRamDevice = true))
    }
}
