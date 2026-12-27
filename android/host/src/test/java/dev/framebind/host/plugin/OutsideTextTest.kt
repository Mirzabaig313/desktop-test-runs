package dev.framebind.host.plugin

import dev.framebind.host.RepositoryFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [OutsideText] against `plugins/outside-text-vectors.txt`, the character sets the Rust test of
 * `framebind_core::plugin::check_outside_text` reads too, and the reader of a lock-screen mode.
 */
class OutsideTextTest {
    /** The code points of the lines `<set> = ..`, read as strictly as the Rust test reads them. */
    private fun sharedSet(set: String): Set<Int> {
        val codes = LinkedHashSet<Int>()
        for (line in RepositoryFile("plugins/outside-text-vectors.txt").text.lines()) {
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" = ")
            assertEquals("not a `SET = CODES` line: $line", 2, parts.size)
            assertTrue("no such set: $line", parts[0] == "refused" || parts[0] == "blank")
            if (parts[0] != set) continue
            val ends = parts[1].split("..").map(::codePoint)
            assertTrue("not a range: $line", ends.size in 1..2)
            for (code in ends.first()..ends.last()) {
                assertTrue("${name(code)} is listed twice", codes.add(code))
            }
        }
        return codes
    }

    private fun codePoint(hex: String): Int {
        assertTrue("$hex has under 4 digits", hex.length >= 4)
        return hex.toInt(16)
    }

    private fun name(code: Int) = "U+%04X".format(code)

    private fun text(code: Int) = String(Character.toChars(code))

    /** Every Unicode scalar value for which [holds] is true. */
    private fun characters(holds: (String) -> Boolean): Set<Int> =
        (0..Character.MAX_CODE_POINT)
            .filter { it !in 0xD800..0xDFFF && holds(text(it)) }
            .toSet()

    @Test
    fun refusedCharactersMatchTheSharedSet() {
        val refused = characters {
            OutsideText.checkOutsideText(it, 4) == OutsideTextError.BadCharacter
        }
        assertEquals(sharedSet("refused"), refused)
    }

    @Test
    fun blankCharactersMatchTheSharedSet() =
        assertEquals(sharedSet("blank"), characters { !OutsideText.showsSomething(it) })

    @Test
    fun aRefusedCharacterIsFoundAnywhere() {
        for (code in sharedSet("refused")) {
            val c = text(code)
            for (s in listOf(c + "ab", "a" + c + "b", "ab" + c)) {
                val fault = OutsideText.checkOutsideText(s, 16)
                assertEquals(name(code), OutsideTextError.BadCharacter, fault)
            }
        }
    }

    @Test
    fun aTextAtTheLimitPasses() {
        assertNull(OutsideText.checkOutsideText("", 0))
        assertNull(OutsideText.checkOutsideText("abcd", 4))
        assertEquals(OutsideTextError.TooLong, OutsideText.checkOutsideText("abcde", 4))
    }

    @Test
    fun theLimitCountsBytes() {
        assertNull(OutsideText.checkOutsideText("\uD83D\uDE00", 4))
        assertEquals(OutsideTextError.TooLong, OutsideText.checkOutsideText("\uD83D\uDE00", 3))
    }

    @Test
    fun theLengthIsCheckedBeforeTheCharacters() =
        assertEquals(OutsideTextError.TooLong, OutsideText.checkOutsideText("abcd\n", 4))

    @Test
    fun blankTitlesShowNothing() {
        for (s in listOf("", "   ", " \u200D\u00A0\uFE0F\u2800")) {
            assertFalse(OutsideText.showsSomething(s))
        }
    }

    @Test
    fun oneVisibleCharacterShowsSomething() {
        for (s in listOf("a", " a", "\u2800a\u200D", "\uD83D\uDE00\uFE0F")) {
            assertTrue(OutsideText.showsSomething(s))
        }
    }

    private fun read(vararg bytes: Int): LockScreen =
        OutsideText.readLockScreen(MessageReader(bytes.map { it.toByte() }.toByteArray()))

    @Test
    fun aLockScreenModeIsReadFromTheWire() {
        assertEquals(LockScreen.Hidden, read(0))
        assertEquals(LockScreen.Shown, read(2))
        assertNull((read(1, 0) as LockScreen.UnlessUserHides).publicTitle)
        val titled = read(1, 1, 1, 0, 0, 0, 'A'.code) as LockScreen.UnlessUserHides
        assertEquals("A", titled.publicTitle)
    }

    @Test
    fun anUnknownLockScreenModeIsRefused() {
        for (bytes in listOf(intArrayOf(3), intArrayOf(255), intArrayOf(), intArrayOf(1, 2))) {
            val result = runCatching { read(*bytes) }
            assertTrue(result.exceptionOrNull() is DecodeException)
        }
    }
}
