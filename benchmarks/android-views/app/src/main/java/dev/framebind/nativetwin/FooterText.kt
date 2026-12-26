package dev.framebind.nativetwin

import java.math.BigDecimal
import java.math.RoundingMode

/**
 * The footer line's text, in the gallery host's old two-number format (framebind-android
 * host/mod.rs `stats_text` until 2026-11-25, `ui … ms · gpu … ms`): the last frame's UI time and
 * render time in ms with two decimals. The gallery now shows three numbers; this twin is
 * frozen and keeps two. Plain Kotlin.
 */
object FooterText {
    const val PLACEHOLDER = "ui -- ms · gpu -- ms"

    /** A render time not known. */
    const val UNKNOWN = -1

    /** Built at most once a second (one string), never per frame. */
    fun format(uiUs: Int, gpuUs: Int): String {
        val sb = StringBuilder(32).append("ui ")
        ms(sb, uiUs)
        sb.append(" ms · gpu ")
        if (gpuUs < 0) sb.append("--") else ms(sb, gpuUs)
        return sb.append(" ms").toString()
    }

    /**
     * [us] as ms with two decimals, rounded as Rust's `{:.2}` rounds the gallery's
     * `f64::from(us) / 1000.0`: the double's exact binary value, an exact tie to even.
     */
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
