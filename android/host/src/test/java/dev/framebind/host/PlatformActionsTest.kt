package dev.framebind.host

import android.content.ActivityNotFoundException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The host actions' plain decisions: which links open, which haptic constant a kind plays on
 * an API level, which requests wait for a started activity, and what a refused start does.
 * The platform calls themselves (the intents, `performHapticFeedback`) run on a phone only.
 */
class PlatformActionsTest {
    @Test
    fun onlyTheFourSchemesOpen() {
        for (url in listOf(
            "https://example.com/a?b#c", "http://example.com", "mailto:a@example.com",
            "tel:+15550100",
        )) {
            assertTrue(url, PlatformActions.opens(url))
        }
        for (url in listOf(
            "intent://example.com#Intent;end", "file:///sdcard/a", "content://x/y",
            "javascript:alert(1)", "market://details?id=a", "httpsx://example.com",
            "example.com", "", ":nothing",
        )) {
            assertFalse(url, PlatformActions.opens(url))
        }
    }

    /** Core queues the scheme in lower case, so the host's check takes no other case. */
    @Test
    fun anUpperCaseSchemeDoesNotOpen() {
        assertFalse(PlatformActions.opens("HTTPS://example.com"))
    }

    @Test
    fun aMissingTextOpensAndSharesNothing() {
        assertFalse(PlatformActions.opens(null))
        assertFalse(PlatformActions.shares(null))
        assertFalse(PlatformActions.shares(""))
        assertTrue(PlatformActions.shares("a text"))
    }

    /** The Kotlin list is the twin of core's `URL_SCHEMES`, as written in the Rust source. */
    @Test
    fun schemesMatchTheRustList() {
        val source = RepositoryFile("crates/framebind-core/src/host_actions/mod.rs").text
        val line = source.lines().singleOrNull { it.startsWith("pub const URL_SCHEMES:") }
            ?: error("host_actions/mod.rs has no one URL_SCHEMES line")
        val rust = Regex("\"([^\"]*)\"").findAll(line.substringAfter("=")).map {
            it.groupValues[1]
        }.toList()
        assertEquals(rust, PlatformActions.URL_SCHEMES)
    }

    /** `openUrl` checks the scheme before it builds the intent (the call needs Android). */
    @Test
    fun openUrlChecksTheSchemeBeforeItStarts() {
        val source = RepositoryFile(
            "android/host/src/main/java/dev/framebind/host/PlatformActions.kt",
        ).text
        val body = source.substringAfter("fun openUrl(", "").substringBefore("\n    }\n")
        val check = body.indexOf("!opens(url)) return")
        val intent = body.indexOf("Intent(")
        check(check >= 0) { "openUrl does not check the scheme" }
        check(intent >= 0 && check < intent) { "openUrl checks the scheme after the intent" }
    }

    @Test
    fun eachHapticKindHasAConstant() {
        // The values of `HapticFeedbackConstants` (android-36 sources), on API 36.
        val want = mapOf(
            HostActivity.HAPTIC_TAP to 1, // VIRTUAL_KEY
            HostActivity.HAPTIC_LONG_PRESS to 0, // LONG_PRESS
            HostActivity.HAPTIC_SELECTION to 26, // SEGMENT_TICK
            HostActivity.HAPTIC_TOGGLE_ON to 21, // TOGGLE_ON
            HostActivity.HAPTIC_TOGGLE_OFF to 22, // TOGGLE_OFF
            HostActivity.HAPTIC_CONFIRM to 16, // CONFIRM
            HostActivity.HAPTIC_REJECT to 17, // REJECT
            HostActivity.HAPTIC_THRESHOLD to 23, // GESTURE_THRESHOLD_ACTIVATE
        )
        for ((kind, constant) in want) {
            assertEquals("kind $kind", constant, PlatformActions.hapticConstant(kind.toLong(), 36))
        }
    }

    @Test
    fun anUnknownHapticKindPlaysNothing() {
        for (kind in listOf(-1L, 8L, 1L shl 32, Long.MAX_VALUE, Long.MIN_VALUE)) {
            assertNull("kind $kind", PlatformActions.hapticConstant(kind, 36))
        }
    }

    @Test
    fun newerConstantsFallBackBelowTheirLevel() {
        // SEGMENT_TICK, TOGGLE_ON, TOGGLE_OFF and GESTURE_THRESHOLD_ACTIVATE are API 34;
        // CONFIRM and REJECT are API 30, the module's minimum (api-versions.xml, android-36).
        val below = mapOf(
            HostActivity.HAPTIC_SELECTION to 4, // CLOCK_TICK
            HostActivity.HAPTIC_TOGGLE_ON to 1, // VIRTUAL_KEY
            HostActivity.HAPTIC_TOGGLE_OFF to 1, // VIRTUAL_KEY
            HostActivity.HAPTIC_THRESHOLD to 0, // LONG_PRESS
            HostActivity.HAPTIC_CONFIRM to 16,
            HostActivity.HAPTIC_REJECT to 17,
        )
        for ((kind, constant) in below) {
            assertEquals("kind $kind", constant, PlatformActions.hapticConstant(kind.toLong(), 33))
            assertEquals("kind $kind", constant, PlatformActions.hapticConstant(kind.toLong(), 30))
        }
        assertEquals(26, PlatformActions.hapticConstant(HostActivity.HAPTIC_SELECTION.toLong(), 34))
        assertEquals(23, PlatformActions.hapticConstant(HostActivity.HAPTIC_THRESHOLD.toLong(), 34))
    }

    @Test
    fun startsAreDroppedWhileStopped() {
        val starts = listOf(
            HostActivity.REQUEST_OPEN_URL, HostActivity.REQUEST_SHARE_TEXT,
            HostActivity.REQUEST_OPEN_APP_SETTINGS,
        )
        for (kind in starts) {
            assertFalse("kind $kind", PlatformActions.runs(kind, started = false))
            assertTrue("kind $kind", PlatformActions.runs(kind, started = true))
        }
        // A haptic starts nothing; every other request keeps its own rules.
        for (kind in listOf(
            HostActivity.REQUEST_HAPTIC, HostActivity.REQUEST_COPY, HostActivity.REQUEST_PASTE,
            HostActivity.REQUEST_FLING_STOP,
        )) {
            assertTrue("kind $kind", PlatformActions.runs(kind, started = false))
        }
    }

    /** A start that no app takes (or that the system refuses) plays the refusal instead. */
    @Test
    fun aRefusedStartPlaysTheRefusal() {
        var refused = 0
        PlatformActions.startOrRefuse({ throw ActivityNotFoundException() }) { refused++ }
        assertEquals(1, refused)
        PlatformActions.startOrRefuse({ throw SecurityException("refused") }) { refused++ }
        assertEquals(2, refused)
        PlatformActions.startOrRefuse({}) { refused++ }
        assertEquals(2, refused)
    }

    @Test(expected = IllegalStateException::class)
    fun anotherFailureIsNotTakenForARefusal() {
        PlatformActions.startOrRefuse({ throw IllegalStateException("bug") }) {}
    }
}
