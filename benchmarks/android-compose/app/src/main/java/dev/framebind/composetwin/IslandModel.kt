package dev.framebind.composetwin

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToLong
import kotlin.math.sign
import kotlin.math.sqrt
import kotlin.math.tanh

data class DpRect(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width: Float get() = right - left
    val height: Float get() = bottom - top
}

object IslandModel {
    const val STIFFNESS = 60f
    const val DAMPING_RATIO = 0.7f
    const val CONTENT_IN_MS = 200
    const val CONTENT_OUT_MS = 150

    const val CONTENT_GAP_DP = 24f
    const val PILL_WIDTH_DP = 120f
    const val PILL_HEIGHT_DP = 36f
    const val PILL_GAP_DP = 8f
    const val MAX_OVERSHOOT_DP = 12f
    const val SHAPE_FADE_PROGRESS = 0.35f
    const val CARD_RADIUS_DP = 20f

    const val SETTLE_PX = 0.5f

    val CORNER_INSET: Float = 1f - 1f / sqrt(2f)

    private const val PILL_RADIUS_DP = PILL_HEIGHT_DP / 2f

    fun pillRect(
        windowWidthDp: Float,
        safeStartDp: Float,
        safeEndDp: Float,
        safeTopDp: Float,
        cardWidthDp: Float,
    ): DpRect {
        val centre = (safeStartDp + windowWidthDp - safeEndDp) / 2f
        val half = min(PILL_WIDTH_DP, cardWidthDp) / 2f
        val top = safeTopDp + PILL_GAP_DP
        return DpRect(centre - half, top, centre + half, top + PILL_HEIGHT_DP)
    }

    fun maxTravelDp(pill: DpRect, card: DpRect): Float = max(
        max(abs(card.left - pill.left), abs(card.top - pill.top)),
        max(abs(card.right - pill.right), abs(card.bottom - pill.bottom)),
    )

    fun shapeRect(p: Float, pill: DpRect, card: DpRect): DpRect = DpRect(
        edge(p, pill.left, card.left),
        edge(p, pill.top, card.top),
        edge(p, pill.right, card.right),
        edge(p, pill.bottom, card.bottom),
    )

    private fun edge(p: Float, from: Float, to: Float): Float {
        val raw = from + p * (to - from)
        if (p <= 1f) return raw
        val direction = sign(to - from)
        val over = (raw - to) * direction
        return to + direction * MAX_OVERSHOOT_DP * tanh(over / MAX_OVERSHOOT_DP)
    }

    fun shapeRadius(p: Float, shape: DpRect): Float {
        val along = PILL_RADIUS_DP + p.coerceIn(0f, 1f) * (CARD_RADIUS_DP - PILL_RADIUS_DP)
        return min(along, max(0f, min(shape.width, shape.height)) / 2f)
    }

    fun shapeAlpha(p: Float): Float = (p / SHAPE_FADE_PROGRESS).coerceIn(0f, 1f)

    fun scrimAlpha(p: Float): Float = p.coerceIn(0f, 1f)

    fun gapDp(shape: DpRect, card: DpRect): Float = max(
        max(0f, max(shape.left - card.left, shape.top - card.top)),
        max(card.right - shape.right, card.bottom - shape.bottom),
    )

    fun contentThresholdDp(radiusDp: Float): Float = CONTENT_GAP_DP - CORNER_INSET * radiusDp

    fun contentStarts(shape: DpRect, card: DpRect, radiusDp: Float): Boolean =
        gapDp(shape, card) <= contentThresholdDp(radiusDp)

    fun visibilityThreshold(travelDp: Float, density: Float): Float =
        SETTLE_PX / max(travelDp * density, 1f)

    fun decelerateQuint(t: Float): Float {
        val u = 1f - t
        return 1f - u * u * u * u * u
    }

    fun accelerateQuint(t: Float): Float = t * t * t * t * t

    fun fadeInStart(level: Float): Float = 1f - (1f - level.coerceIn(0f, 1f)).pow(0.2f)

    fun fadeOutStart(level: Float): Float = (1f - level.coerceIn(0f, 1f)).pow(0.2f)

    fun fadeDurationMs(totalMs: Int, start: Float): Long =
        ((1f - start.coerceIn(0f, 1f)) * totalMs).roundToLong()

    fun fadeInEasing(start: Float, fraction: Float): Float {
        val level = decelerateQuint(start)
        if (level >= 1f) return 1f
        return (decelerateQuint(start + fraction * (1f - start)) - level) / (1f - level)
    }

    fun fadeOutEasing(start: Float, fraction: Float): Float {
        val level = 1f - accelerateQuint(start)
        if (level <= 0f) return 1f
        return 1f - (1f - accelerateQuint(start + fraction * (1f - start))) / level
    }
}
