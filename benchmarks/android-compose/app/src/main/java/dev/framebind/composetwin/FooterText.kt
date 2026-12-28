package dev.framebind.composetwin

import java.math.BigDecimal
import java.math.RoundingMode

object FooterText {
    const val PLACEHOLDER = "ui -- ms · render -- ms · gpu -- ms"

    const val UNKNOWN = -1

    fun format(uiUs: Int, renderUs: Int, gpuUs: Int): String {
        val sb = StringBuilder(64).append("ui ")
        ms(sb, uiUs)
        sb.append(" ms · render ")
        if (renderUs < 0) sb.append("--") else ms(sb, renderUs)
        sb.append(" ms · gpu ")
        if (gpuUs < 0) sb.append("--") else ms(sb, gpuUs)
        return sb.append(" ms").toString()
    }

    fun gpuMicros(gpuNanos: Long): Int {
        if (gpuNanos < 0) return UNKNOWN
        return (gpuNanos / 1_000).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }

    private fun ms(sb: StringBuilder, us: Int) {
        sb.append(
            BigDecimal(us.coerceAtLeast(0) / 1000.0)
                .setScale(2, RoundingMode.HALF_EVEN)
                .toPlainString(),
        )
    }
}

class FooterGate {
    private var shownNanos = Long.MIN_VALUE

    fun due(nowNanos: Long): Boolean {
        if (shownNanos != Long.MIN_VALUE && nowNanos - shownNanos < PERIOD_NS) return false
        shownNanos = nowNanos
        return true
    }

    private companion object {
        const val PERIOD_NS = 1_000_000_000L
    }
}
