package dev.framebind.nativetwin

import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.sin
import kotlin.math.cos
import kotlin.math.sqrt

class Spring(val stiffness: Float, val dampingRatio: Float) {
    var position = 0f
    var velocity = 0f
    var target = 0f

    private val omega: Double
    private val zeta: Double

    init {
        val k = if (stiffness.isFinite() && stiffness > 0f) stiffness else 700f
        val z = if (dampingRatio.isFinite() && dampingRatio >= 0f) dampingRatio else 1f
        omega = sqrt(k.coerceIn(25f, 1e6f).toDouble())
        zeta = z.coerceIn(0.05f, 10f).toDouble()
    }

    fun isSettled(): Boolean = abs(position - target) < SETTLE && abs(velocity) < SETTLE

    fun step(dtSeconds: Float): Boolean {
        var left = if (dtSeconds.isFinite()) maxOf(dtSeconds.toDouble(), 0.0) else 0.0
        var x = (position - target).toDouble()
        var v = velocity.toDouble()
        while (true) {
            if (abs(x) < SETTLE && abs(v) < SETTLE) {
                position = target
                velocity = 0f
                return false
            }
            if (left <= 0.0) break
            val h = minOf(left, SUBSTEP_S)
            left -= h
            if (abs(zeta - 1.0) < 1e-4) {
                val e = exp(-omega * h)
                val b = v + omega * x
                val nx = (x + b * h) * e
                v = (v - omega * b * h) * e
                x = nx
            } else if (zeta < 1.0) {
                val wd = omega * sqrt(1.0 - zeta * zeta)
                val a = zeta * omega
                val e = exp(-a * h)
                val s = sin(wd * h)
                val c = cos(wd * h)
                val nx = e * (x * c + (v + a * x) / wd * s)
                v = e * (v * c - (a * v + omega * omega * x) / wd * s)
                x = nx
            } else {
                val s = sqrt(zeta * zeta - 1.0)
                val r1 = -omega / (zeta + s)
                val r2 = -omega * (zeta + s)
                val c1 = (v - r2 * x) / (r1 - r2)
                val c2 = x - c1
                val e1 = exp(r1 * h)
                val e2 = exp(r2 * h)
                x = c1 * e1 + c2 * e2
                v = c1 * r1 * e1 + c2 * r2 * e2
            }
        }
        position = (target + x).toFloat()
        velocity = v.toFloat()
        return true
    }

    companion object {
        private const val SETTLE = 0.01
        private const val SUBSTEP_S = 0.004

        fun snappy() = Spring(700f, 1f)

        fun gentle() = Spring(300f, 0.85f)

        fun bouncy() = Spring(400f, 0.6f)
    }
}
