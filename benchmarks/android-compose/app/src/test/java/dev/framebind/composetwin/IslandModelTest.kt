package dev.framebind.composetwin

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan
import kotlin.math.exp
import kotlin.math.sqrt
import kotlin.math.tanh
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The island dialog's geometry, gap rule and spring values, against the design's example
 * (2026-12-03-island-dialog, sections 5.2, 6.1 and 7.2): the Poco's window of 390
 * dp, a status bar of 32 dp, a card 358 dp wide and 200 dp high whose bottom edge is 440 dp
 * below the pill's.
 */
class IslandModelTest {
    private val pill = IslandModel.pillRect(
        windowWidthDp = 390f,
        safeStartDp = 0f,
        safeEndDp = 0f,
        safeTopDp = 32f,
        cardWidthDp = 358f,
    )
    private val card = DpRect(left = 16f, top = 316f, right = 374f, bottom = 516f)

    private fun assertRect(want: DpRect, got: DpRect, delta: Float = 0.001f) {
        assertEquals("left", want.left, got.left, delta)
        assertEquals("top", want.top, got.top, delta)
        assertEquals("right", want.right, got.right, delta)
        assertEquals("bottom", want.bottom, got.bottom, delta)
    }

    @Test
    fun pillSitsBelowTheSafeTop() {
        assertRect(DpRect(135f, 40f, 255f, 76f), pill)
    }

    @Test
    fun pillIsCenteredOnTheSafeLine() {
        val shifted = IslandModel.pillRect(390f, 20f, 0f, 32f, 358f)
        assertEquals(205f, (shifted.left + shifted.right) / 2f, 0.001f)
    }

    @Test
    fun pillIsNeverWiderThanCard() {
        val narrow = IslandModel.pillRect(390f, 0f, 0f, 32f, 90f)
        assertEquals(90f, narrow.width, 0.001f)
    }

    @Test
    fun exampleTravelIsTheBottomEdges440() {
        assertEquals(440f, IslandModel.maxTravelDp(pill, card), 0.001f)
    }

    @Test
    fun shapeIsThePillAtZero() {
        assertRect(pill, IslandModel.shapeRect(0f, pill, card))
    }

    @Test
    fun shapeIsTheCardAtOne() {
        assertRect(card, IslandModel.shapeRect(1f, pill, card))
    }

    @Test
    fun shapeWidthGrowsByTheExample238() {
        val start = IslandModel.shapeRect(0f, pill, card)
        val end = IslandModel.shapeRect(1f, pill, card)
        assertEquals(238f, end.width - start.width, 0.001f)
    }

    @Test
    fun eachEdgeIsHalfWayAtHalf() {
        val half = IslandModel.shapeRect(0.5f, pill, card)
        assertRect(DpRect(75.5f, 178f, 314.5f, 296f), half)
    }

    @Test
    fun overshootMovesEdgesPastTheCard() {
        val past = IslandModel.shapeRect(1.046f, pill, card)
        assertTrue(past.bottom > card.bottom)
        assertTrue(past.top > card.top)
        assertTrue(past.left < card.left)
        assertTrue(past.right > card.right)
    }

    @Test
    fun overshootStaysBelowTheCap() {
        val far = IslandModel.shapeRect(1.1f, pill, card)
        assertTrue(far.bottom - card.bottom < IslandModel.MAX_OVERSHOOT_DP)
        assertTrue(far.bottom - card.bottom > 0.99f * IslandModel.MAX_OVERSHOOT_DP)
    }

    @Test
    fun overshootFollowsTheTanhCurve() {
        val raw = 0.05f * 440f
        val want = card.bottom + 12f * tanh(raw / 12f)
        assertEquals(want, IslandModel.shapeRect(1.05f, pill, card).bottom, 0.001f)
    }

    @Test
    fun theCardsRadiusIsTheOverlayLevelsRadius() {
        assertEquals(Tokens.radius.xl, IslandModel.CARD_RADIUS_DP, 0f)
    }

    @Test
    fun radiusStartsAsAFullPill() {
        assertEquals(18f, IslandModel.shapeRadius(0f, pill), 0.001f)
    }

    @Test
    fun radiusEndsAtTheCardsRadius() {
        assertEquals(20f, IslandModel.shapeRadius(1f, card), 0.001f)
    }

    @Test
    fun radiusIsHalfWayAtHalf() {
        val half = IslandModel.shapeRect(0.5f, pill, card)
        assertEquals(19f, IslandModel.shapeRadius(0.5f, half), 0.001f)
    }

    @Test
    fun radiusIsAtMostHalfTheSide() {
        assertEquals(5f, IslandModel.shapeRadius(0f, DpRect(0f, 0f, 20f, 10f)), 0.001f)
    }

    @Test
    fun radiusOfAnEmptyShapeIsZero() {
        assertEquals(0f, IslandModel.shapeRadius(0f, DpRect(0f, 0f, 0f, 0f)), 0f)
    }

    @Test
    fun shapeAlphaRisesOverThirtyFivePercent() {
        assertEquals(0.35f, IslandModel.SHAPE_FADE_PROGRESS, 0f)
        assertEquals(0f, IslandModel.shapeAlpha(0f), 0f)
        assertEquals(0f, IslandModel.shapeAlpha(-0.2f), 0f)
        assertEquals(0.5f, IslandModel.shapeAlpha(0.175f), 0.001f)
        assertEquals(0.1f / 0.35f, IslandModel.shapeAlpha(0.1f), 0.001f)
        assertEquals(1f, IslandModel.shapeAlpha(0.35f), 0f)
        assertEquals(1f, IslandModel.shapeAlpha(1.04f), 0f)
    }

    @Test
    fun scrimAlphaFollowsProgress() {
        assertEquals(0f, IslandModel.scrimAlpha(-0.1f), 0f)
        assertEquals(0.3f, IslandModel.scrimAlpha(0.3f), 0.001f)
        assertEquals(1f, IslandModel.scrimAlpha(1.04f), 0f)
    }

    @Test
    fun gapIsTheLargestInsideEdge() {
        val shape = DpRect(card.left + 2f, card.top + 5f, card.right - 3f, card.bottom - 19.3f)
        assertEquals(19.3f, IslandModel.gapDp(shape, card), 0.001f)
    }

    @Test
    fun gapIsZeroOnceShapeCoversCard() {
        assertEquals(0f, IslandModel.gapDp(card, card), 0f)
        assertEquals(0f, IslandModel.gapDp(card.copy(bottom = card.bottom + 8f), card), 0f)
    }

    @Test
    fun thresholdIncludesTheCornerTerm() {
        assertEquals(24f - (1f - 1f / sqrt(2f)) * 16f, IslandModel.contentThresholdDp(16f), 0.001f)
        assertEquals(19.31f, IslandModel.contentThresholdDp(16f), 0.01f)
    }

    @Test
    fun contentWaitsAt19Point4Short() {
        assertFalse(IslandModel.contentStarts(card.copy(bottom = card.bottom - 19.4f), card, 16f))
    }

    @Test
    fun contentStartsAt19Point3Short() {
        assertTrue(IslandModel.contentStarts(card.copy(bottom = card.bottom - 19.3f), card, 16f))
    }

    @Test
    fun contentStartsAtTheThreshold() {
        val r = 14f
        val at = card.copy(bottom = card.bottom - IslandModel.contentThresholdDp(r) + 0.01f)
        val past = card.copy(bottom = card.bottom - IslandModel.contentThresholdDp(r) - 0.01f)
        assertTrue(IslandModel.contentStarts(at, card, r))
        assertFalse(IslandModel.contentStarts(past, card, r))
    }

    @Test
    fun cornerSitsOnTheCircleAtThreshold() {
        val r = 16f
        // The content's corner is CONTENT_GAP_DP in from two card edges.
        val inset = IslandModel.CONTENT_GAP_DP - IslandModel.contentThresholdDp(r)
        assertEquals(r, distanceFromCornerCenter(inset, r), 0.001f)
    }

    @Test
    fun contentCornerIsOutsideWithoutTheCornerTerm() {
        // A threshold of 24 dp (no corner term) leaves the corner at the box's own corner.
        assertTrue(distanceFromCornerCenter(0f, 16f) > 16f)
    }

    private fun distanceFromCornerCenter(inset: Float, radius: Float): Float {
        val dx = radius - inset
        return sqrt(dx * dx + dx * dx)
    }

    /** The closed-form crossing of the gap rule for a progress that rises from the pill. */
    private fun latchProgress(pill: DpRect, card: DpRect): Float {
        val travel = IslandModel.gapDp(pill, card)
        val pillRadius = IslandModel.PILL_HEIGHT_DP / 2f
        val slope = IslandModel.CARD_RADIUS_DP - pillRadius
        val above = travel - IslandModel.CONTENT_GAP_DP + IslandModel.CORNER_INSET * pillRadius
        val below = travel - IslandModel.CORNER_INSET * slope
        return (above / below).coerceIn(0f, 1f)
    }

    private fun startsAt(p: Float, pill: DpRect = this.pill, card: DpRect = this.card): Boolean {
        val shape = IslandModel.shapeRect(p, pill, card)
        return IslandModel.contentStarts(shape, card, IslandModel.shapeRadius(p, shape))
    }

    @Test
    fun exampleLatchIsNearNinetyFivePointNine() {
        assertEquals(0.9587f, latchProgress(pill, card), 0.001f)
    }

    @Test
    fun contentWaitsJustBeforeTheLatch() {
        assertFalse(startsAt(latchProgress(pill, card) - 0.001f))
    }

    @Test
    fun contentStartsJustAfterTheLatch() {
        assertTrue(startsAt(latchProgress(pill, card) + 0.001f))
    }

    @Test
    fun shortCardLatchesBeforeTallCard() {
        val short = card.copy(bottom = card.top + 80f)
        val tall = card.copy(bottom = 800f)
        assertTrue(latchProgress(pill, short) < latchProgress(pill, card))
        assertTrue(latchProgress(pill, card) < latchProgress(pill, tall))
    }

    @Test
    fun coveredCardLatchesAtOnce() {
        assertTrue(startsAt(0f, card, card))
    }

    @Test
    fun springStiffnessIsThePhonesTuning() {
        assertEquals(60f, IslandModel.STIFFNESS, 0f)
    }

    @Test
    fun springFirstReachesTheCardAfter424Ms() {
        // The underdamped step response, 1 - e^(-zw t) (cos wd t + (zw / wd) sin wd t): the
        // gallery's spring on the same two numbers first crosses 1 at 425 ms in 8.3 ms steps.
        val w = sqrt(IslandModel.STIFFNESS)
        val zw = IslandModel.DAMPING_RATIO * w
        val wd = w * sqrt(1f - IslandModel.DAMPING_RATIO * IslandModel.DAMPING_RATIO)
        val firstReach = (PI.toFloat() - atan(wd / zw)) / wd
        assertEquals(0.4241f, firstReach, 0.0005f)
        val peakAt = PI.toFloat() / wd
        val peak = 1f + exp(-zw * peakAt)
        assertEquals(0.568f, peakAt, 0.001f)
        assertEquals(1.046f, peak, 0.001f)
    }

    @Test
    fun springDampingRatioIsTheDesigns() {
        assertEquals(0.7f, IslandModel.DAMPING_RATIO, 0f)
    }

    @Test
    fun contentFadesInOver200Ms() {
        assertEquals(200, IslandModel.CONTENT_IN_MS)
    }

    @Test
    fun contentFadesOutOver150Ms() {
        assertEquals(150, IslandModel.CONTENT_OUT_MS)
    }

    @Test
    fun settleThresholdIsHalfAPixelOfTravel() {
        assertEquals(0.00035f, IslandModel.visibilityThreshold(440f, 3.25f), 0.000001f)
        assertEquals(0.5f / (100f * 2f), IslandModel.visibilityThreshold(100f, 2f), 0.0000001f)
    }

    @Test
    fun settleThresholdOfNoTravelIsFinite() {
        assertTrue(IslandModel.visibilityThreshold(0f, 3.25f).isFinite())
    }

    @Test
    fun quintCurvesRunFromZeroToOne() {
        assertEquals(0f, IslandModel.decelerateQuint(0f), 0f)
        assertEquals(1f, IslandModel.decelerateQuint(1f), 0f)
        assertEquals(0.96875f, IslandModel.decelerateQuint(0.5f), 0.0001f)
        assertEquals(0f, IslandModel.accelerateQuint(0f), 0f)
        assertEquals(1f, IslandModel.accelerateQuint(1f), 0f)
        assertEquals(0.03125f, IslandModel.accelerateQuint(0.5f), 0.0001f)
    }

    @Test
    fun fadeInStartInvertsTheCurve() {
        for (level in listOf(0f, 0.2f, 0.5f, 0.9f, 1f)) {
            val t = IslandModel.fadeInStart(level)
            assertEquals(level, IslandModel.decelerateQuint(t), 0.0001f)
        }
    }

    @Test
    fun fadeOutStartInvertsTheCurve() {
        for (level in listOf(0f, 0.2f, 0.5f, 0.9f, 1f)) {
            val t = IslandModel.fadeOutStart(level)
            assertEquals(level, 1f - IslandModel.accelerateQuint(t), 0.0001f)
        }
    }

    @Test
    fun fullFadeOutStartsAtCurveStart() {
        assertEquals(0f, IslandModel.fadeOutStart(1f), 0.0001f)
        val total = IslandModel.CONTENT_OUT_MS
        assertEquals(total.toLong(), IslandModel.fadeDurationMs(total, 0f))
    }

    @Test
    fun fadeOutFromAHigherLevelRunsLonger() {
        val total = IslandModel.CONTENT_OUT_MS
        val low = IslandModel.fadeDurationMs(total, IslandModel.fadeOutStart(0.2f))
        val high = IslandModel.fadeDurationMs(total, IslandModel.fadeOutStart(0.9f))
        assertTrue(high > low)
    }

    @Test
    fun halfFadeInRunsShorterThanFull() {
        val total = IslandModel.CONTENT_IN_MS
        val half = IslandModel.fadeDurationMs(total, IslandModel.fadeInStart(0.5f))
        assertTrue(half < IslandModel.fadeDurationMs(total, IslandModel.fadeInStart(0f)))
        assertEquals(200L, IslandModel.fadeDurationMs(total, 0f))
    }

    @Test
    fun fadeInEasingRunsFromZeroToOne() {
        val start = IslandModel.fadeInStart(0.4f)
        assertEquals(0f, IslandModel.fadeInEasing(start, 0f), 0.0001f)
        assertEquals(1f, IslandModel.fadeInEasing(start, 1f), 0.0001f)
    }

    @Test
    fun fadeOutEasingRunsFromZeroToOne() {
        val start = IslandModel.fadeOutStart(0.4f)
        assertEquals(0f, IslandModel.fadeOutEasing(start, 0f), 0.0001f)
        assertEquals(1f, IslandModel.fadeOutEasing(start, 1f), 0.0001f)
    }

    @Test
    fun fadeInTweenFollowsTheCurve() {
        val level = 0.4f
        val start = IslandModel.fadeInStart(level)
        val f = 0.5f
        val tween = level + (1f - level) * IslandModel.fadeInEasing(start, f)
        val curve = IslandModel.decelerateQuint(start + f * (1f - start))
        assertEquals(curve, tween, 0.0001f)
    }

    @Test
    fun fadeOutTweenFollowsTheCurve() {
        val level = 0.4f
        val start = IslandModel.fadeOutStart(level)
        val f = 0.5f
        val tween = level * (1f - IslandModel.fadeOutEasing(start, f))
        val curve = 1f - IslandModel.accelerateQuint(start + f * (1f - start))
        assertEquals(curve, tween, 0.0001f)
    }

    @Test
    fun anEmptyFadeOutHasNoDuration() {
        val total = IslandModel.CONTENT_OUT_MS
        assertEquals(0L, IslandModel.fadeDurationMs(total, IslandModel.fadeOutStart(0f)))
        assertTrue(abs(IslandModel.fadeOutStart(0f) - 1f) < 0.0001f)
    }
}
