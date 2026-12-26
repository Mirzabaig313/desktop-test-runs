package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Test

/** The power-saving decision: the battery saver or a low-memory device, either one. */
class PowerSavingTest {
    @Test
    fun eitherInputAsksToUseLess() {
        assertEquals(false, PowerSaving.combine(powerSaveMode = false, lowRamDevice = false))
        assertEquals(true, PowerSaving.combine(powerSaveMode = true, lowRamDevice = false))
        assertEquals(true, PowerSaving.combine(powerSaveMode = false, lowRamDevice = true))
        assertEquals(true, PowerSaving.combine(powerSaveMode = true, lowRamDevice = true))
    }
}
