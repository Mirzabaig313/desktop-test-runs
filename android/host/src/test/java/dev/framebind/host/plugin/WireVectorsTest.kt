package dev.framebind.host.plugin

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/**
 * [WireVectors]' readers of the plugins' vector files, through their public names only, as a
 * plugin module outside `:host` sees them: the three-part sections, plain hex and hex fields.
 */
class WireVectorsTest {
    @Test
    fun sectionsSplitAtTheInvalidLine() {
        val text = "# header\n\nstate => - => -\n# invalid\nstate => 00 => BadMessage\n"
        val sections = WireVectors.sections(text)
        assertEquals(1, sections.valid.size)
        assertEquals("state", sections.valid[0].method)
        assertEquals("-", sections.valid[0].middle)
        assertEquals("-", sections.valid[0].last)
        assertEquals(1, sections.invalid.size)
        assertEquals("00", sections.invalid[0].middle)
        assertEquals("BadMessage", sections.invalid[0].last)
    }

    @Test
    fun aLineNotOfThreePartsIsRefused() {
        for (line in listOf("state => -", "a => b => c => d", "a=>b=>c")) {
            assertThrows(line, IllegalArgumentException::class.java) {
                WireVectors.sections(line)
            }
        }
    }

    @Test
    fun plainHexReadsTwoDigitsAByte() {
        assertArrayEquals(ByteArray(0), WireVectors.hexBytes(""))
        assertArrayEquals(byteArrayOf(0, 0x7f, -1), WireVectors.hexBytes("007fff"))
    }

    @Test
    fun plainHexRefusesDashRepeatsAndLooseDigits() {
        val bad = listOf("-", "61{3}", "0", "abc", "AB", "+f", "-f", "0g", "00 ", " 00")
        for (hex in bad) {
            assertThrows(hex, IllegalArgumentException::class.java) { WireVectors.hexBytes(hex) }
        }
    }

    @Test
    fun aHexFieldReadsDashAndRepeats() {
        assertArrayEquals(ByteArray(0), WireVectors.hexField("-"))
        assertArrayEquals(byteArrayOf(0, 0x7f, -1), WireVectors.hexField("007fff"))
        assertArrayEquals(byteArrayOf(1, 0x61, 0x61, 0x61, 2), WireVectors.hexField("0161{3}02"))
        assertEquals(33_554_432, WireVectors.hexField("61{33554432}").size)
        assertEquals(WireVectors.MAX_EXPANDED_BYTES, WireVectors.hexField("61{67108864}").size)
    }

    @Test
    fun aHexFieldRefusesBadRepeats() {
        val bad = listOf("{2}", "00{", "00{}", "00{0}", "00{-1}", "00{+1}", "00{x}", "--",
            "AB", "0", "00{67108865}", "0000{67108864}", "00{99999999999}")
        for (hex in bad) {
            assertThrows(hex, IllegalArgumentException::class.java) { WireVectors.hexField(hex) }
        }
    }

    @Test
    fun hexTextIsLowercaseAndDashWhenEmpty() {
        assertEquals("-", WireVectors.hexText(ByteArray(0)))
        assertEquals("007fff", WireVectors.hexText(byteArrayOf(0, 0x7f, -1)))
        assertEquals("deadbeef", WireVectors.hexText(WireVectors.hexBytes("deadbeef")))
    }
}
