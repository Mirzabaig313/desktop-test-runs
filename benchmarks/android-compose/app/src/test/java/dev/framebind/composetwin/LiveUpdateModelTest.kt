package dev.framebind.composetwin

import android.content.ActivityNotFoundException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Live update page's content and notification plan as plain values, against the gallery's
 * card (`live_update/mod.rs`) and the plugin's `NotificationPlan`: the same fixed strings, bars,
 * lock-screen modes, timeouts and branches by API level.
 */
class LiveUpdateModelTest {
    private val journeyColors = listOf(
        0xFF1E88E5.toInt(),
        0xFF43A047.toInt(),
        0xFFFB8C00.toInt(),
        0xFF8E24AA.toInt(),
    )

    private fun content(sample: Sample, value: Int = 0, lock: LockChoice = LockChoice.HIDDEN) =
        LiveUpdateModel.content(sample, value, lock)

    @Test
    fun theProgressSampleStartsAtZeroPercent() {
        val c = content(Sample.PROGRESS)
        assertEquals("Sample progress", c.title)
        assertEquals("Fixed sample text from the gallery", c.text)
        assertEquals("0%", c.chipText)
        assertEquals(LiveProgress.Determinate(0, 100), c.progress)
        assertNull(c.countdownMs)
        assertEquals(LockChoice.HIDDEN, c.lock)
    }

    @Test
    fun theProgressChipFollowsTheBar() {
        val c = content(Sample.PROGRESS, 40)
        assertEquals("40%", c.chipText)
        assertEquals(LiveProgress.Determinate(40, 100), c.progress)
    }

    @Test
    fun theJourneyHasFourSegmentsOfTwentyFive() {
        val c = content(Sample.JOURNEY, 30)
        assertEquals("Sample journey", c.title)
        assertEquals("30%", c.chipText)
        val bar = c.progress as LiveProgress.Journey
        assertEquals(30, bar.value)
        assertEquals(listOf(25, 25, 25, 25), bar.segments.map { it.length })
        assertEquals(journeyColors, bar.segments.map { it.argb })
    }

    @Test
    fun journeyPointsAreAt25And75() {
        val bar = content(Sample.JOURNEY).progress as LiveProgress.Journey
        assertEquals(listOf(25, 75), bar.points.map { it.position })
        assertEquals(listOf(-1, -1), bar.points.map { it.argb })
    }

    @Test
    fun countdownHasTenMinutesNoBarNoChip() {
        val c = content(Sample.COUNTDOWN)
        assertEquals("Sample countdown", c.title)
        assertEquals(600_000L, c.countdownMs)
        assertNull(c.progress)
        assertNull(c.chipText)
    }

    @Test
    fun everySampleHasFixedTextAndLockChoice() {
        for (sample in Sample.values()) {
            val c = content(sample, 0, LockChoice.SHOWN)
            assertEquals("Fixed sample text from the gallery", c.text)
            assertEquals(LockChoice.SHOWN, c.lock)
        }
    }

    @Test
    fun advanceMovesTenAndHoldsAtTheEnd() {
        assertEquals(10, LiveUpdateModel.nextValue(0))
        assertEquals(100, LiveUpdateModel.nextValue(95))
        assertEquals(100, LiveUpdateModel.nextValue(100))
    }

    @Test
    fun anAutoStepMovesOneAndStopsAtEnd() {
        assertEquals(1, LiveUpdateModel.nextValue(0, LiveUpdateModel.AUTO_STEP))
        assertEquals(100, LiveUpdateModel.nextValue(100, LiveUpdateModel.AUTO_STEP))
    }

    @Test
    fun hiddenIsSecretWithNoPublicTitle() {
        val plan = LiveUpdateModel.plan(content(Sample.PROGRESS), 36)
        assertEquals(LiveVisibility.SECRET, plan.visibility)
        assertNull(plan.publicTitle)
    }

    @Test
    fun publicTitleIsPrivateWithTheFixedTitle() {
        val plan = LiveUpdateModel.plan(content(Sample.PROGRESS, 0, LockChoice.PUBLIC_TITLE), 36)
        assertEquals(LiveVisibility.PRIVATE, plan.visibility)
        assertEquals("Sample public title", plan.publicTitle)
    }

    @Test
    fun shownIsPublicVisibility() {
        val plan = LiveUpdateModel.plan(content(Sample.PROGRESS, 0, LockChoice.SHOWN), 36)
        assertEquals(LiveVisibility.PUBLIC, plan.visibility)
        assertNull(plan.publicTitle)
    }

    @Test
    fun api36HasStyledBarChipAndPromotionRequest() {
        val plan = LiveUpdateModel.plan(content(Sample.PROGRESS, 20), 36)
        assertEquals(PlanBar.Styled(20, listOf(PlanSegment(100, null)), emptyList()), plan.bar)
        assertEquals("20%", plan.chipText)
        assertTrue(plan.requestPromotion)
        assertEquals(LiveCategory.PROGRESS, plan.category)
    }

    @Test
    fun api35HasPlainBarNoChipNoRequest() {
        val plan = LiveUpdateModel.plan(content(Sample.PROGRESS, 20), 35)
        assertEquals(PlanBar.Plain(100, 20), plan.bar)
        assertNull(plan.chipText)
        assertEquals(false, plan.requestPromotion)
    }

    @Test
    fun styledJourneyKeepsSegmentsPointsAndColours() {
        val bar = LiveUpdateModel.plan(content(Sample.JOURNEY, 60), 36).bar as PlanBar.Styled
        assertEquals(60, bar.value)
        assertEquals(journeyColors, bar.segments.map { it.argb })
        assertEquals(listOf(25, 75), bar.points.map { it.position })
    }

    @Test
    fun aPlainJourneyIsItsSumAndValue() {
        val plan = LiveUpdateModel.plan(content(Sample.JOURNEY, 60), 35)
        assertEquals(PlanBar.Plain(100, 60), plan.bar)
    }

    @Test
    fun theCountdownIsAStopwatchWithNoBar() {
        val plan = LiveUpdateModel.plan(content(Sample.COUNTDOWN), 36)
        assertEquals(LiveCategory.STOPWATCH, plan.category)
        assertEquals(600_000L, plan.countdownMs)
        assertEquals(PlanBar.None, plan.bar)
    }

    @Test
    fun plainShowTimesOutAfterDefaultStaleTime() {
        assertEquals(120_000L, LiveUpdateModel.timeoutMs(content(Sample.PROGRESS)))
        assertEquals(120_000L, LiveUpdateModel.plan(content(Sample.JOURNEY), 36).timeoutMs)
    }

    @Test
    fun countdownTimesOutMinuteAfterItsEnd() {
        assertEquals(660_000L, LiveUpdateModel.timeoutMs(content(Sample.COUNTDOWN)))
        assertEquals(660_000L, LiveUpdateModel.plan(content(Sample.COUNTDOWN), 36).timeoutMs)
    }

    @Test
    fun aPreviousPromotedCopyMeansPromoted() {
        assertEquals(Promotion.PROMOTED, LiveUpdateModel.promotionOf(true, 36) { false })
        assertEquals(Promotion.PROMOTED, LiveUpdateModel.promotionOf(true, 35) { false })
    }

    @Test
    fun belowApi36PromotionIsUnsupported() {
        assertEquals(Promotion.UNSUPPORTED, LiveUpdateModel.promotionOf(false, 35) { true })
    }

    @Test
    fun liveUpdatesTurnedOffMeansNotAllowed() {
        assertEquals(Promotion.NOT_ALLOWED, LiveUpdateModel.promotionOf(false, 36) { false })
    }

    @Test
    fun otherwisePromotionIsRequested() {
        assertEquals(Promotion.REQUESTED, LiveUpdateModel.promotionOf(false, 36) { true })
    }

    @Test
    fun userChoiceIsNotAskedWhenAnswerKnown() {
        val ask = { error("asked") }
        assertEquals(Promotion.PROMOTED, LiveUpdateModel.promotionOf(true, 36, ask))
        assertEquals(Promotion.UNSUPPORTED, LiveUpdateModel.promotionOf(false, 35, ask))
    }

    @Test
    fun stateLineSaysWhatTheCardSays() {
        val text = LiveUpdateModel::stateText
        assertEquals("starting", text(LiveState.Starting))
        assertEquals("shown, promoted", text(LiveState.Shown(Promotion.PROMOTED)))
        assertEquals("shown, promotion requested", text(LiveState.Shown(Promotion.REQUESTED)))
        assertEquals("shown, promotion not allowed", text(LiveState.Shown(Promotion.NOT_ALLOWED)))
        assertEquals("shown, promotion unsupported", text(LiveState.Shown(Promotion.UNSUPPORTED)))
        val off = LiveState.Refused(Refusal.NOTIFICATIONS_OFF)
        assertEquals("refused: notifications off", text(off))
        assertEquals("refused: channel off", text(LiveState.Refused(Refusal.CHANNEL_OFF)))
        assertEquals("refused: failed", text(LiveState.Refused(Refusal.FAILED)))
        assertEquals("removed from the shade", text(LiveState.Removed))
        assertEquals("ended", text(LiveState.Ended))
    }

    @Test
    fun accessLineSaysWhatTheCardSays() {
        assertEquals(
            "notifications on, promotion allowed, platform level 36",
            LiveUpdateModel.accessText(true, PromotionAccess.ALLOWED, 36),
        )
        assertEquals(
            "notifications off, promotion unsupported, platform level 35",
            LiveUpdateModel.accessText(false, PromotionAccess.UNSUPPORTED, 35),
        )
        assertEquals(
            "notifications on, promotion not allowed, platform level 36",
            LiveUpdateModel.accessText(true, PromotionAccess.NOT_ALLOWED, 36),
        )
    }

    @Test
    fun openedLineSaysWhatTheCardSays() {
        assertEquals("opened", SettingsOutcome.OPENED.line)
        assertEquals("no such page on this phone", SettingsOutcome.NO_PAGE.line)
        assertEquals("plugin error -1", SettingsOutcome.FAILED.line)
    }

    @Test
    fun theSettingsPageOpensWhenTheStartReturns() {
        var started = 0
        assertEquals(SettingsOutcome.OPENED, LiveUpdateModel.openSettings(36) { started++ })
        assertEquals(1, started)
    }

    @Test
    fun belowApi36NothingIsStarted() {
        var started = 0
        assertEquals(SettingsOutcome.NO_PAGE, LiveUpdateModel.openSettings(35) { started++ })
        assertEquals(0, started)
    }

    @Test
    fun aMissingPageIsNoSuchPage() {
        val outcome = LiveUpdateModel.openSettings(36) { throw ActivityNotFoundException() }
        assertEquals(SettingsOutcome.NO_PAGE, outcome)
    }

    @Test
    fun anyOtherStartFailureIsAnError() {
        val outcome = LiveUpdateModel.openSettings(36) { throw SecurityException() }
        assertEquals(SettingsOutcome.FAILED, outcome)
    }

    @Test(expected = OutOfMemoryError::class)
    fun aVirtualMachineErrorIsNotCaught() {
        LiveUpdateModel.openSettings(36) { throw OutOfMemoryError() }
    }

    @Test
    fun fiveResultLinesInTheGalleryCardsOrder() {
        val lines = LiveUpdateModel.resultLines(
            "shown, promoted", LockChoice.PUBLIC_TITLE, true, "access text", "page text",
        )
        assertEquals(
            listOf("shown, promoted", "public title", "on", "access text", "page text"),
            lines,
        )
    }

    @Test
    fun autoAdvanceOffReadsOff() {
        val lines = LiveUpdateModel.resultLines("a", LockChoice.HIDDEN, false, "b", "c")
        assertEquals(listOf("a", "hidden", "off", "b", "c"), lines)
    }

    @Test
    fun theLockLineSaysTheModeInWords() {
        assertEquals("hidden", LockChoice.HIDDEN.words)
        assertEquals("public title", LockChoice.PUBLIC_TITLE.words)
        assertEquals("shown", LockChoice.SHOWN.words)
    }

    @Test
    fun theIdleLinesAreTheGalleryCards() {
        assertEquals("not started", LiveUpdateModel.NOT_STARTED)
        assertEquals("not read yet", LiveUpdateModel.ACCESS_UNREAD)
        assertEquals("not opened yet", LiveUpdateModel.PAGE_UNOPENED)
    }
}
