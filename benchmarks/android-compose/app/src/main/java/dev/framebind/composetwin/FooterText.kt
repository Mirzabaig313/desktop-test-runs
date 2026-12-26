package dev.framebind.composetwin

import java.math.BigDecimal
import java.math.RoundingMode

/**
 * The footer line's text, in the gallery host's format (framebind-android host/mod.rs
 * `stats_text`): the last frame's UI time, render-thread CPU time and GPU time in ms with two
 * decimals. The platform-views twin's FooterText.kt keeps the old two-number line. Plain Kotlin.
 */
object FooterText {
    const val PLACEHOLDER = "ui -- ms · render -- ms · gpu -- ms"

    /** A time not known. */
    const val UNKNOWN = -1

    /** Built at most once a second (one string), never per frame. */
    fun format(uiUs: Int, renderUs: Int, gpuUs: Int): String {
        val sb = StringBuilder(64).append("ui ")
        ms(sb, uiUs)
        sb.append(" ms · render ")
        if (renderUs < 0) sb.append("--") else ms(sb, renderUs)
        sb.append(" ms · gpu ")
        if (gpuUs < 0) sb.append("--") else ms(sb, gpuUs)
        return sb.append(" ms").toString()
    }

    /** The GPU time in µs from `FrameMetrics.GPU_DURATION` in ns; a negative value is unknown. */
    fun gpuMicros(gpuNanos: Long): Int {
        if (gpuNanos < 0) return UNKNOWN
        return (gpuNanos / 1_000).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }

    /** [us] as ms with two decimals, rounded as Rust's `{:.2}` (exact binary value, ties even). */
    private fun ms(sb: StringBuilder, us: Int) {
        sb.append(
            BigDecimal(us.coerceAtLeast(0) / 1000.0)
                .setScale(2, RoundingMode.HALF_EVEN)
                .toPlainString(),
        )
    }
}

/** Says when the footer is due: at most once a second, as the gallery's `STATS_PERIOD_NS`. */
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
