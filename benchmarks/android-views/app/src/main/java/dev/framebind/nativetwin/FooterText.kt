package dev.framebind.nativetwin

import java.math.BigDecimal
import java.math.RoundingMode

object FooterText {
    const val PLACEHOLDER = "ui -- ms · gpu -- ms"

    const val UNKNOWN = -1

    fun format(uiUs: Int, gpuUs: Int): String {
        val sb = StringBuilder(32).append("ui ")
        ms(sb, uiUs)
        sb.append(" ms · gpu ")
        if (gpuUs < 0) sb.append("--") else ms(sb, gpuUs)
        return sb.append(" ms").toString()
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
