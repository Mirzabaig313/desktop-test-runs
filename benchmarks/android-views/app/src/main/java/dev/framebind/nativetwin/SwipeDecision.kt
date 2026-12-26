package dev.framebind.nativetwin

import kotlin.math.abs
import kotlin.math.sign

/**
 * The swipe rules of crates/framebind-widgets/src/swipe/mod.rs for a row that swipes towards the
 * end (right) only, in dp: the content follows the finger 1:1 to the right (at most the
 * width), is resisted to the left (at most 15% of the width), and a release commits past 40%
 * of the width (unless flung back faster than 1000 dp/s) or faster than 1000 dp/s after 8 dp.
 * Plain Kotlin, so the JVM tests can check it.
 */
class SwipeDecision(var width: Float) {
    /** The x shown for an unresisted finger distance [raw]. */
    fun band(raw: Float): Float = when {
        raw == 0f || !raw.isFinite() -> 0f
        raw > 0f -> minOf(raw, width)
        else -> -rubber(-raw, width * MAX_RESISTED)
    }

    /** The finger distance that shows [x]: the inverse of [band], for a grab mid-motion. */
    fun unband(x: Float): Float = if (x >= 0f) x else -unrubber(-x, width * MAX_RESISTED)

    /** Whether a release with the content at [x] moving at [velocity] (dp/s) commits. */
    fun commits(x: Float, velocity: Float): Boolean {
        val v = capVelocity(velocity)
        val s = sign(x)
        val far = abs(x) > COMMIT_SHARE * width && v * s > -COMMIT_SPEED
        val fast = v * s > COMMIT_SPEED && abs(x) > MIN_FLING_TRAVEL
        return width > 0f && x > 0f && (far || fast)
    }

    companion object {
        const val COMMIT_SHARE = 0.4f
        const val COMMIT_SPEED = 1_000f
        const val MIN_FLING_TRAVEL = 8f
        const val MAX_RESISTED = 0.15f
        const val MAX_SPEED = 8_000f
        /** A slide out is done this close to the edge, in dp. */
        const val OUT_DP = 0.5f
        private const val RESISTANCE = 0.55f

        fun capVelocity(v: Float): Float =
            if (v.isFinite()) v.coerceIn(-MAX_SPEED, MAX_SPEED) else 0f

        private fun rubber(x: Float, cap: Float): Float =
            if (cap <= 0f || x <= 0f) 0f else cap * RESISTANCE * x / (cap + RESISTANCE * x)

        private fun unrubber(r: Float, cap: Float): Float {
            if (cap <= 0f || r <= 0f) return 0f
            val c = minOf(r, cap * 0.999f)
            return cap * c / (RESISTANCE * (cap - c))
        }
    }
}
