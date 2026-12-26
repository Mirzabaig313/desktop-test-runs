package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Test

/** The reduce-motion decision: the platform's animator duration scale, 0 meaning off. */
class ReduceMotionTest {
    @Test
    fun onlyAScaleOfZeroTurnsAnimationsOff() {
        assertEquals(true, ReduceMotion.fromScale(0f))
        assertEquals(false, ReduceMotion.fromScale(1f))
        assertEquals(false, ReduceMotion.fromScale(0.5f))
        assertEquals(false, ReduceMotion.fromScale(10f))
    }

    @Test
    fun aScaleThatIsNotANumberLeavesAnimationsOn() {
        assertEquals(false, ReduceMotion.fromScale(Float.NaN))
    }

    @Test
    fun aNegativeScaleLeavesAnimationsOn() {
        assertEquals(false, ReduceMotion.fromScale(-1f))
    }
}
