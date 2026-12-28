package dev.framebind.nativetwin

import kotlin.math.abs
import kotlin.math.sign

class SwipeDecision(var width: Float) {
    fun band(raw: Float): Float = when {
        raw == 0f || !raw.isFinite() -> 0f
        raw > 0f -> minOf(raw, width)
        else -> -rubber(-raw, width * MAX_RESISTED)
    }

    fun unband(x: Float): Float = if (x >= 0f) x else -unrubber(-x, width * MAX_RESISTED)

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
