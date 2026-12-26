package dev.framebind.nativetwin

import kotlin.math.abs
import kotlin.math.pow

/**
 * The easing curves of framebind-core (`Easing::ease` in animation/mod.rs), as plain functions:
 * progress in 0..1 to eased progress, clamped, NaN as 0, the ends exact. [Easing] turns them into
 * interpolators; the JVM tests check them against the core's values.
 */
object Curves {
    private fun clamp(t: Float): Float = if (t.isNaN()) 0f else t.coerceIn(0f, 1f)

    fun linear(t: Float): Float = clamp(t)

    fun easeOut(t: Float): Float {
        val x = clamp(t)
        return 1f - (1f - x).pow(3)
    }

    fun easeInOut(t: Float): Float {
        val x = clamp(t)
        if (x == 0f || x == 1f) return x
        return if (x < 0.5f) 4f * x * x * x else 1f - (-2f * x + 2f).pow(3) / 2f
    }

    /** cubic-bezier(0.2, 0, 0, 1), solved as the core solves it. */
    fun standard(t: Float): Float {
        val x = clamp(t)
        if (x == 0f || x == 1f) return x
        return cubicBezier(0.2, 0.0, 0.0, 1.0, x.toDouble()).coerceIn(0.0, 1.0).toFloat()
    }

    private fun cubicBezier(x1: Double, y1: Double, x2: Double, y2: Double, x: Double): Double {
        val cx = 3.0 * x1
        val bx = 3.0 * (x2 - x1) - cx
        val ax = 1.0 - cx - bx
        val cy = 3.0 * y1
        val by = 3.0 * (y2 - y1) - cy
        val ay = 1.0 - cy - by
        fun curveX(t: Double) = ((ax * t + bx) * t + cx) * t
        fun slopeX(t: Double) = (3.0 * ax * t + 2.0 * bx) * t + cx
        val eps = 1e-7
        var t = x
        var solved = false
        for (i in 0 until 8) {
            val error = curveX(t) - x
            if (abs(error) < eps) {
                solved = true
                break
            }
            val slope = slopeX(t)
            if (abs(slope) < 1e-6) break
            t -= error / slope
            if (t < 0.0 || t > 1.0) break
        }
        if (!solved) {
            var lo = 0.0
            var hi = 1.0
            t = x
            for (i in 0 until 60) {
                val error = curveX(t) - x
                if (abs(error) < eps) break
                if (error < 0.0) lo = t else hi = t
                t = (lo + hi) / 2.0
            }
        }
        return ((ay * t + by) * t + cy) * t
    }
}
