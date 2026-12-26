package dev.framebind.plugin.liveupdate

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The small icon is looked up once and its id kept: a show builds the notification (and with a
 * public version, a second one) and must not make a package-manager binder call for each.
 */
class SmallIconTest {
    private var reads = 0

    private fun icon(named: Int, fallback: Int = FALLBACK) =
        SmallIcon({ reads++; named }, fallback)

    @Test
    fun nothingIsReadBeforeTheFirstUse() {
        icon(NAMED)
        assertEquals(0, reads)
    }

    @Test
    fun manyBuildsMakeOneRead() {
        val icon = icon(NAMED)
        repeat(5) { icon.id }
        assertEquals(1, reads)
    }

    @Test
    fun aNamedIconWinsOverTheFallback() {
        assertEquals(NAMED, icon(NAMED).id)
    }

    @Test
    fun noNamedIconGivesTheFallback() {
        assertEquals(FALLBACK, icon(0).id)
    }

    @Test
    fun aFailedReadIsTriedAgain() {
        var attempts = 0
        val icon = SmallIcon({
            attempts++
            if (attempts == 1) throw IllegalStateException("not yet")
            NAMED
        }, FALLBACK)
        assertTrue(runCatching { icon.id }.isFailure)
        assertEquals(NAMED, icon.id)
        assertEquals(NAMED, icon.id)
        assertEquals(2, attempts)
    }

    @Test
    fun builderReadsIconThroughKeptId() {
        val file = File("src/main/java/dev/framebind/plugin/liveupdate/AndroidNotifications.kt")
        assertTrue(file.isFile)
        val code = file.readText()
            .replace(Regex("/\\*.*?\\*/", RegexOption.DOT_MATCHES_ALL), "")
            .lines().joinToString("\n") { it.substringBefore("//") }
        assertEquals(2, Regex("setSmallIcon\\(smallIcon\\.id\\)").findAll(code).count())
        assertEquals(1, Regex("\\bSmallIcon\\(").findAll(code).count())
        assertEquals(1, Regex("getApplicationInfo\\(").findAll(code).count())
        assertFalse(code.contains("smallIcon()"))
    }

    private companion object {
        const val NAMED = 7
        const val FALLBACK = 3
    }
}
