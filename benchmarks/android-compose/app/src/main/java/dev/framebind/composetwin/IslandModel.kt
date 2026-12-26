package dev.framebind.composetwin

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToLong
import kotlin.math.sign
import kotlin.math.sqrt
import kotlin.math.tanh

/** A rectangle in dp. Plain Kotlin, so the JVM tests can read it. */
data class DpRect(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width: Float get() = right - left
    val height: Float get() = bottom - top
}

/**
 * The island dialog's geometry, gap rule and spring values, copied from the design
 * (2026-12-03-island-dialog, sections 5.2, 6.1 and 7.2). All lengths are dp in the
 * dialog's box, the whole window here. Plain Kotlin, so the JVM tests can read it.
 *
 * Compose's `spring(dampingRatio, stiffness)` is a unit-mass spring with the same two numbers as
 * the gallery's `SpringConfig`, so the values copy over unconverted. The stiffness is the
 * maintainer's tuning on the phone (600 looked too fast, 160 still fast, 100 good, and on
 * 2026-12-05 the maintainer chose 60 with the longer content fades), the same value as the
 * gallery's default `ISLAND_STIFFNESS`. The two fade times and the shape's fade match
 * `CONTENT_IN_MS`, `CONTENT_OUT_MS` and `SHAPE_FADE_PROGRESS` in
 * `crates/framebind-widgets/src/dialog/island/mod.rs`.
 */
object IslandModel {
    const val STIFFNESS = 60f
    const val DAMPING_RATIO = 0.7f
    const val CONTENT_IN_MS = 200
    const val CONTENT_OUT_MS = 150

    /** The card's padding: the content sits at least this far inside the card's box. */
    const val CONTENT_GAP_DP = 24f
    const val PILL_WIDTH_DP = 120f
    const val PILL_HEIGHT_DP = 36f
    const val PILL_GAP_DP = 8f
    const val MAX_OVERSHOOT_DP = 12f
    const val SHAPE_FADE_PROGRESS = 0.35f
    const val CARD_RADIUS_DP = 20f

    /** The half-pixel settle rule of the gallery's navigator and island. */
    const val SETTLE_PX = 0.5f

    /** The share of a corner's radius that a content corner may lie inside the shape's box. */
    val CORNER_INSET: Float = 1f - 1f / sqrt(2f)

    private const val PILL_RADIUS_DP = PILL_HEIGHT_DP / 2f

    /** The pill: centred on the safe area's line, [PILL_GAP_DP] below its top, a full pill. */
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

    /** The largest distance one of the four edges travels from the pill to the card. */
    fun maxTravelDp(pill: DpRect, card: DpRect): Float = max(
        max(abs(card.left - pill.left), abs(card.top - pill.top)),
        max(abs(card.right - pill.right), abs(card.bottom - pill.bottom)),
    )

    /**
     * The shape at progress [p]: each edge moves from the pill's to the card's on its own. Past
     * the card an edge's distance beyond its rest place is softened to
     * `MAX_OVERSHOOT_DP * tanh(raw / MAX_OVERSHOOT_DP)`.
     */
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

    /** The corner radius: a full pill to the card's radius, never above half the smaller side. */
    fun shapeRadius(p: Float, shape: DpRect): Float {
        val along = PILL_RADIUS_DP + p.coerceIn(0f, 1f) * (CARD_RADIUS_DP - PILL_RADIUS_DP)
        return min(along, max(0f, min(shape.width, shape.height)) / 2f)
    }

    /** The shape's share of its colour's alpha: it appears over the first 35% of progress. */
    fun shapeAlpha(p: Float): Float = (p / SHAPE_FADE_PROGRESS).coerceIn(0f, 1f)

    /** The scrim's share of its colour's alpha. */
    fun scrimAlpha(p: Float): Float = p.coerceIn(0f, 1f)

    /** The largest distance by which one edge of [shape] lies inside [card] (0 once it covers). */
    fun gapDp(shape: DpRect, card: DpRect): Float = max(
        max(0f, max(shape.left - card.left, shape.top - card.top)),
        max(card.right - shape.right, card.bottom - shape.bottom),
    )

    /** The gap up to which a content corner is inside a shape corner of radius [radiusDp]. */
    fun contentThresholdDp(radiusDp: Float): Float = CONTENT_GAP_DP - CORNER_INSET * radiusDp

    /** Whether the content starts to fade in: the gap is within the threshold. */
    fun contentStarts(shape: DpRect, card: DpRect, radiusDp: Float): Boolean =
        gapDp(shape, card) <= contentThresholdDp(radiusDp)

    /**
     * Half a pixel of the largest travel, in units of the progress (0 to 1): the spring's
     * `visibilityThreshold`, so it settles by the gallery's half-pixel rule (Compose's default of
     * 0.01 would stop 4.4 dp short on a 440 dp travel).
     */
    fun visibilityThreshold(travelDp: Float, density: Float): Float =
        SETTLE_PX / max(travelDp * density, 1f)

    /** The content's fade-in curve: `1 - (1 - t)^5`. */
    fun decelerateQuint(t: Float): Float {
        val u = 1f - t
        return 1f - u * u * u * u * u
    }

    /** The content's fade-out curve: `t^5`. */
    fun accelerateQuint(t: Float): Float = t * t * t * t * t

    /** The time on the fade-in curve at which its level is [level]: `1 - (1 - t)^5 = level`. */
    fun fadeInStart(level: Float): Float = 1f - (1f - level.coerceIn(0f, 1f)).pow(0.2f)

    /** The time on the fade-out curve at which its level is [level]: `1 - t^5 = level`. */
    fun fadeOutStart(level: Float): Float = (1f - level.coerceIn(0f, 1f)).pow(0.2f)

    /** What is left of a fade of [totalMs] that starts at curve time [start]. */
    fun fadeDurationMs(totalMs: Int, start: Float): Long =
        ((1f - start.coerceIn(0f, 1f)) * totalMs).roundToLong()

    /**
     * The easing of a tween from the fade-in curve's level at [start] to 1 over the rest of the
     * curve, at the share [fraction] of the tween's time: the curve itself, rescaled to the tween.
     */
    fun fadeInEasing(start: Float, fraction: Float): Float {
        val level = decelerateQuint(start)
        if (level >= 1f) return 1f
        return (decelerateQuint(start + fraction * (1f - start)) - level) / (1f - level)
    }

    /** The same for the fade-out curve, from its level at [start] down to 0. */
    fun fadeOutEasing(start: Float, fraction: Float): Float {
        val level = 1f - accelerateQuint(start)
        if (level <= 0f) return 1f
        return 1f - (1f - accelerateQuint(start + fraction * (1f - start))) / level
    }
}
