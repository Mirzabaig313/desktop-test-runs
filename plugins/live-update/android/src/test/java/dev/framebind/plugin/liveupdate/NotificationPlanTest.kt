package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.Visibility
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the plugin posts for each content, at each API level, as plain values. */
class NotificationPlanTest {
    private fun plan(c: LiveContent, platformLevel: Int = 36) =
        NotificationPlan.of(c, platformLevel)

    private val journeyContent = content(
        progress = Progress.Journey(
            value = 30,
            segments = listOf(Segment(10, 0xFF0000FFL), Segment(40, 0x00FF00FFL)),
            points = listOf(Point(10, 0x0000FFFFL)),
        ),
    )

    @Test
    fun api36RequestsPromotionWithAChip() {
        val p = plan(content(chipText = "40%"), platformLevel = 36)
        assertTrue(p.requestPromotion)
        assertEquals("40%", p.chipText)
    }

    @Test
    fun belowApi36HasNoPromotionOrChip() {
        for (platformLevel in listOf(30, 31, 32, 33, 34, 35)) {
            val p = plan(content(chipText = "40%"), platformLevel)
            assertFalse("level $platformLevel", p.requestPromotion)
            assertNull("level $platformLevel", p.chipText)
        }
    }

    @Test
    fun aDeterminateBarFollowsTheLevel() {
        val c = content(progress = Progress.Determinate(40, 100))
        val styled = plan(c, 36).progress as PlanProgress.Styled
        assertEquals(40, styled.value)
        assertFalse(styled.indeterminate)
        assertEquals(listOf(100), styled.segments.map { it.length })
        assertTrue(styled.points.isEmpty())
        val plain = plan(c, 35).progress as PlanProgress.Plain
        assertEquals(Triple(100, 40, false), Triple(plain.max, plain.value, plain.indeterminate))
    }

    @Test
    fun anIndeterminateBarFollowsTheLevel() {
        val c = content(progress = Progress.Indeterminate)
        assertTrue((plan(c, 36).progress as PlanProgress.Styled).indeterminate)
        assertTrue((plan(c, 30).progress as PlanProgress.Plain).indeterminate)
    }

    @Test
    fun noProgressIsNoBarAtAnyLevel() {
        for (platformLevel in listOf(30, 36)) {
            assertEquals(PlanProgress.None, plan(content(), platformLevel).progress)
        }
    }

    @Test
    fun api36JourneyKeepsSegmentsAndPoints() {
        val styled = plan(journeyContent, 36).progress as PlanProgress.Styled
        assertEquals(30, styled.value)
        assertEquals(listOf(10, 40), styled.segments.map { it.length })
        val colors = styled.segments.map { it.argb }
        assertEquals(listOf(0xFFFF0000.toInt(), 0xFF00FF00.toInt()), colors)
        assertEquals(listOf(10), styled.points.map { it.position })
        assertEquals(listOf(0xFF0000FF.toInt()), styled.points.map { it.argb })
    }

    @Test
    fun belowApi36AJourneyIsItsSum() {
        val plain = plan(journeyContent, 35).progress as PlanProgress.Plain
        assertEquals(Triple(50, 30, false), Triple(plain.max, plain.value, plain.indeterminate))
    }

    @Test
    fun aColorKeepsItsAlpha() {
        val c = content(
            progress = Progress.Journey(0, listOf(Segment(5, 0x11223344L)), emptyList()),
        )
        val styled = plan(c, 36).progress as PlanProgress.Styled
        assertEquals(0x44112233, styled.segments[0].argb)
    }

    @Test
    fun theLockScreenModesMapToTheirVisibility() {
        assertEquals(Visibility.Secret, plan(content(lockScreen = LockScreen.Hidden)).visibility)
        assertEquals(Visibility.Public, plan(content(lockScreen = LockScreen.Shown)).visibility)
        val unlessHidden = plan(content(lockScreen = LockScreen.UnlessUserHides("Upload")))
        assertEquals(Visibility.Private, unlessHidden.visibility)
    }

    @Test
    fun theDefaultLockScreenIsHidden() {
        val p = plan(content())
        assertEquals(Visibility.Secret, p.visibility)
        assertNull(p.publicTitle)
    }

    @Test
    fun onlyThePrivateModeCarriesAPublicTitle() {
        assertEquals(
            "Upload",
            plan(content(lockScreen = LockScreen.UnlessUserHides("Upload"))).publicTitle,
        )
        assertNull(plan(content(lockScreen = LockScreen.UnlessUserHides(null))).publicTitle)
        assertNull(plan(content(lockScreen = LockScreen.Shown)).publicTitle)
        assertNull(plan(content(lockScreen = LockScreen.Hidden)).publicTitle)
    }

    @Test
    fun aCountdownIsAStopwatch() {
        assertEquals(Category.Stopwatch, plan(content(countdownMs = 5_000)).category)
        assertEquals(5_000L, plan(content(countdownMs = 5_000)).countdownMs)
        assertEquals(Category.Progress, plan(content()).category)
        assertNull(plan(content()).countdownMs)
    }

    @Test
    fun theTimeoutIsTheModelsTimeout() {
        assertEquals(120_000L, plan(content()).timeoutMs)
        assertEquals(660_000L, plan(content(countdownMs = 600_000)).timeoutMs)
    }

    @Test
    fun theTextsCarryOver() {
        val p = plan(content(title = "T", text = "X"))
        assertEquals("T", p.title)
        assertEquals("X", p.text)
    }

    @Test
    fun printingAPlanShowsNoText() {
        val p = plan(
            content(
                title = "SECRET-TITLE",
                text = "SECRET-TEXT",
                chipText = "SECRET-CHIP",
                lockScreen = LockScreen.UnlessUserHides("SECRET-PUBLIC"),
            ),
        )
        assertFalse(p.toString().contains("SECRET"))
    }
}
