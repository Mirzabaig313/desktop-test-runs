package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.WireVectors.hexBytes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** Every rule of [LiveContentModel], one negative test each (the same cases as the Rust crate). */
class LiveContentModelTest {
    private fun refusal(block: () -> Unit): ContentRefusal {
        try {
            block()
        } catch (e: ContentRefusal) {
            return e
        }
        fail("not refused")
        throw AssertionError()
    }

    private fun assertRefused(fault: Fault, field: Field?, c: LiveContent) {
        val e = refusal { LiveContentModel.check(c) }
        assertEquals(fault, e.fault)
        assertEquals(field, e.field)
    }

    private fun assertAccepted(c: LiveContent) = LiveContentModel.check(c)

    private fun journey(
        value: Long = 0,
        segments: List<Segment> = listOf(Segment(10, 0)),
        points: List<Point> = emptyList(),
    ) = content(progress = Progress.Journey(value, segments, points))

    // Defaults.

    @Test
    fun aTitleAloneIsValid() = assertAccepted(content())

    @Test
    fun theDefaultsAreHiddenAndTwoMinutes() {
        assertEquals(LiveContentModel.DEFAULT_STALE_AFTER_MS, 120_000L)
        assertEquals(LockScreen.Hidden, content().lockScreen)
        assertEquals(120_000L, content().staleAfterMs)
    }

    @Test
    fun theLimitsAreThoseOfTheDesign() {
        assertEquals(4, LiveContentModel.MAX_LIVE_UPDATES)
        assertEquals(96, LiveContentModel.MAX_TITLE_BYTES)
        assertEquals(192, LiveContentModel.MAX_TEXT_BYTES)
        assertEquals(28, LiveContentModel.MAX_CHIP_TEXT_BYTES)
        assertEquals(10, LiveContentModel.MAX_SEGMENTS)
        assertEquals(4, LiveContentModel.MAX_POINTS)
        assertEquals(Int.MAX_VALUE.toLong(), LiveContentModel.MAX_PROGRESS)
        assertEquals(60_000L, LiveContentModel.MIN_STALE_AFTER_MS)
        assertEquals(86_400_000L, LiveContentModel.MAX_STALE_AFTER_MS)
        assertEquals(86_400_000L, LiveContentModel.MAX_COUNTDOWN_MS)
        assertEquals(1_000L, LiveContentModel.MIN_UPDATE_INTERVAL_MS)
        assertEquals(60_000L, LiveContentModel.COUNTDOWN_GRACE_MS)
        assertEquals(1_024, LiveContentModel.MAX_MESSAGE_BYTES)
    }

    // Title.

    @Test
    fun anEmptyTitleIsRefused() = assertRefused(Fault.EmptyTitle, null, content(title = ""))

    @Test
    fun aTitleOfSpacesIsRefused() = assertRefused(Fault.EmptyTitle, null, content(title = "   "))

    @Test
    fun aNoBreakSpaceTitleIsRefused() =
        assertRefused(Fault.EmptyTitle, null, content(title = "\u00A0"))

    @Test
    fun aTitleOfSpacesAndJoinersIsRefused() =
        assertRefused(Fault.EmptyTitle, null, content(title = " \u200D \u200C"))

    @Test
    fun otherSpaceCharactersAloneMakeAnEmptyTitle() {
        for (c in listOf(0x1680, 0x2000, 0x200A, 0x202F, 0x205F, 0x3000)) {
            val s = String(Character.toChars(c))
            assertRefused(Fault.EmptyTitle, null, content(title = s + s))
        }
    }

    // Characters that show nothing and are accepted in a text: a title of only these, white
    // space and joiners is empty. The ranges are the Rust crate's.
    private val blankCharacters: List<Int> =
        (0xE0000..0xE007F).toList() + (0xFE00..0xFE0F) + (0xE0100..0xE01EF) +
            listOf(0x180E, 0x034F, 0x2061, 0x2062, 0x2063, 0x2064, 0x2800)

    private fun text(code: Int) = String(Character.toChars(code))

    @Test
    fun invisibleCharactersAloneMakeAnEmptyTitle() {
        for (c in blankCharacters) {
            assertRefused(Fault.EmptyTitle, null, content(title = text(c) + text(c)))
        }
    }

    @Test
    fun aMixOfInvisibleCharactersIsAnEmptyTitle() {
        val mix = " " + text(0x2800) + "\u200D" + text(0xFE0F) + "\u00A0" + text(0xE0067)
        assertRefused(Fault.EmptyTitle, null, content(title = mix))
    }

    @Test
    fun oneVisibleCharacterMakesATitleValid() {
        for (c in blankCharacters) {
            assertAccepted(content(title = "a" + text(c) + "b"))
            assertAccepted(content(title = text(c) + "a"))
        }
    }

    @Test
    fun invisibleCharactersAreAcceptedInsideEveryText() {
        for (c in blankCharacters) {
            val s = "a" + text(c) + "b"
            assertAccepted(content(text = s, chipText = s))
            assertAccepted(content(lockScreen = LockScreen.UnlessUserHides(s)))
        }
    }

    @Test
    fun charactersBesideTheInvisibleRangesAreVisible() {
        val beside = listOf(
            0xE0080, 0xDFFFF, 0xFE10, 0xFDFF, 0xE01F0, 0xE00FF, 0x180D, 0x180F, 0x034E, 0x0350,
            0x2065, 0x27FF, 0x2801,
        )
        for (c in beside) {
            assertAccepted(content(title = text(c)))
        }
    }

    @Test
    fun refusedInvisibleCharactersAreNotAnEmptyTitle() =
        assertRefused(Fault.BadCharacter, Field.Title, content(title = "\u200B\u200B"))

    @Test
    fun aTitleAtTheByteLimitIsAccepted() {
        assertAccepted(content(title = "a".repeat(96)))
        assertAccepted(content(title = "\uD83D\uDE00".repeat(24)))
    }

    @Test
    fun aTitleOverTheLimitIsRefused() {
        assertRefused(Fault.TooLong, Field.Title, content(title = "a".repeat(97)))
        assertRefused(Fault.TooLong, Field.Title, content(title = "\uD83D\uDE00".repeat(24) + "a"))
    }

    @Test
    fun theLimitCountsBytesNotCharacters() {
        // 49 characters of 2 bytes each: 98 bytes.
        assertRefused(Fault.TooLong, Field.Title, content(title = "\u00E4".repeat(49)))
        assertAccepted(content(title = "\u00E4".repeat(48)))
        // 33 characters of 3 bytes each: 99 bytes.
        assertRefused(Fault.TooLong, Field.Title, content(title = "\u2603".repeat(33)))
    }

    // Text, chip text, public title, channel name.

    @Test
    fun theTextLimitIsEnforced() {
        assertAccepted(content(text = "a".repeat(192)))
        assertRefused(Fault.TooLong, Field.Text, content(text = "a".repeat(193)))
    }

    @Test
    fun theChipTextLimitIsEnforced() {
        assertAccepted(content(chipText = "\uD83D\uDE00".repeat(7)))
        val tooLong = "\uD83D\uDE00".repeat(7) + "a"
        assertRefused(Fault.TooLong, Field.ChipText, content(chipText = tooLong))
    }

    @Test
    fun thePublicTitleLimitIsEnforced() {
        assertAccepted(content(lockScreen = LockScreen.UnlessUserHides("a".repeat(96))))
        assertRefused(
            Fault.TooLong,
            Field.PublicTitle,
            content(lockScreen = LockScreen.UnlessUserHides("a".repeat(97))),
        )
    }

    @Test
    fun emptyOptionalTextsAreAccepted() {
        assertAccepted(content(text = "", chipText = ""))
        assertAccepted(content(lockScreen = LockScreen.UnlessUserHides("")))
        assertAccepted(content(lockScreen = LockScreen.UnlessUserHides(null)))
    }

    @Test
    fun theChannelNameLimitIsEnforced() {
        fun name(text: String) =
            LiveContentModel.readChannelName(MessageWriter().str(text).finish())
        assertEquals("a".repeat(96), name("a".repeat(96)))
        assertEquals("TooLong(ChannelName)", refusal { name("a".repeat(97)) }.vectorName)
        assertEquals("OutOfRange(ChannelName)", refusal { name("") }.vectorName)
    }

    // Characters.

    private val refusedCharacters: List<Int> =
        (0x00..0x1F) + 0x7F + (0x80..0x9F) + listOf(0x2028, 0x2029, 0x200E, 0x200F, 0x061C) +
            (0x202A..0x202E) + (0x2066..0x2069) +
            listOf(0x200B, 0x2060, 0xFEFF, 0x00AD, 0x3164, 0x115F, 0x1160, 0xFFA0)

    private val acceptedNeighbours: List<Int> =
        listOf(0x2027, 0x202F, 0x2065, 0x206A, 0x061B, 0x061D, 0x200D, 0x200C, 0x00A0, 0x20, 0xA1)

    private fun withCharacter(c: Int, field: Field): LiveContent {
        val text = "a" + String(Character.toChars(c)) + "b"
        return when (field) {
            Field.Title -> content(title = text)
            Field.Text -> content(text = text)
            Field.ChipText -> content(chipText = text)
            Field.PublicTitle -> content(lockScreen = LockScreen.UnlessUserHides(text))
            else -> error("no such text field")
        }
    }

    @Test
    fun everyRefusedCharacterIsRefusedInEveryText() {
        for (field in listOf(Field.Title, Field.Text, Field.ChipText, Field.PublicTitle)) {
            for (c in refusedCharacters) {
                assertRefused(Fault.BadCharacter, field, withCharacter(c, field))
            }
        }
        val name = { c: Int -> MessageWriter().str("a" + String(Character.toChars(c))).finish() }
        for (c in refusedCharacters) {
            val e = refusal { LiveContentModel.readChannelName(name(c)) }
            assertEquals(Fault.BadCharacter, e.fault)
            assertEquals(Field.ChannelName, e.field)
        }
    }

    @Test
    fun charactersBesideRefusedRangesAreAccepted() {
        for (field in listOf(Field.Title, Field.Text, Field.ChipText, Field.PublicTitle)) {
            for (c in acceptedNeighbours) assertAccepted(withCharacter(c, field))
        }
        assertAccepted(content(title = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"))
    }

    @Test
    fun theLengthIsCheckedBeforeTheCharacters() {
        val long = "a".repeat(97) + "\u0007"
        assertRefused(Fault.TooLong, Field.Title, content(title = long))
    }

    // Progress.

    @Test
    fun aDeterminateProgressIsChecked() {
        assertAccepted(content(progress = Progress.Determinate(0, 1)))
        assertAccepted(content(progress = Progress.Determinate(5, 5)))
        assertAccepted(content(progress = Progress.Determinate(2_147_483_647, 2_147_483_647)))
        val noMax = content(progress = Progress.Determinate(0, 0))
        assertRefused(Fault.OutOfRange, Field.Progress, noMax)
        val overMax = content(progress = Progress.Determinate(6, 5))
        assertRefused(Fault.OutOfRange, Field.Progress, overMax)
        assertRefused(
            Fault.OutOfRange,
            Field.Progress,
            content(progress = Progress.Determinate(0, 2_147_483_648)),
        )
    }

    @Test
    fun aJourneyAtEveryLimitIsAccepted() {
        val segments = List(10) { Segment(1, 0) }
        val points = List(4) { Point(it + 1L, 0) }
        assertAccepted(journey(value = 10, segments = segments, points = points))
    }

    @Test
    fun tooManySegmentsOrPointsAreRefused() {
        val eleven = journey(segments = List(11) { Segment(1, 0) })
        assertRefused(Fault.TooManyItems, Field.Segments, eleven)
        assertRefused(
            Fault.TooManyItems,
            Field.Points,
            journey(segments = listOf(Segment(100, 0)), points = List(5) { Point(it + 1L, 0) }),
        )
    }

    @Test
    fun noSegmentsOrAZeroSegmentIsRefused() {
        assertRefused(Fault.OutOfRange, Field.Segments, journey(segments = emptyList()))
        assertRefused(
            Fault.OutOfRange,
            Field.Segments,
            journey(segments = listOf(Segment(5, 0), Segment(0, 0))),
        )
    }

    @Test
    fun edgePointsAreRefused() {
        for (position in listOf(0L, 10L, 11L)) {
            assertRefused(
                Fault.OutOfRange,
                Field.Points,
                journey(points = listOf(Point(position, 0))),
            )
        }
        assertAccepted(journey(points = listOf(Point(9, 0))))
    }

    @Test
    fun aJourneySummingPastTheMaximumIsRefused() {
        val two = listOf(Segment(2_147_483_647, 0), Segment(1, 0))
        assertRefused(Fault.OutOfRange, Field.Progress, journey(segments = two))
    }

    @Test
    fun theJourneySumDoesNotWrap() {
        // These lengths sum to 4_294_967_297, which wraps to 1 in 32 bits.
        val wrapping = listOf(Segment(2_147_483_648, 0), Segment(2_147_483_648, 0), Segment(1, 0))
        assertRefused(Fault.OutOfRange, Field.Progress, journey(segments = wrapping))
    }

    @Test
    fun aJourneyValueOverTheSumIsRefused() {
        assertRefused(Fault.OutOfRange, Field.Progress, journey(value = 11))
        assertAccepted(journey(value = 10))
    }

    // Countdown and stale-after time.

    @Test
    fun theCountdownIsChecked() {
        assertAccepted(content(countdownMs = 1))
        assertAccepted(content(countdownMs = 86_400_000))
        assertRefused(Fault.OutOfRange, Field.Countdown, content(countdownMs = 0))
        assertRefused(Fault.OutOfRange, Field.Countdown, content(countdownMs = 86_400_001))
    }

    @Test
    fun theStaleAfterTimeIsChecked() {
        assertAccepted(content(staleAfterMs = 60_000))
        assertAccepted(content(staleAfterMs = 86_400_000))
        assertRefused(Fault.OutOfRange, Field.StaleAfter, content(staleAfterMs = 59_999))
        assertRefused(Fault.OutOfRange, Field.StaleAfter, content(staleAfterMs = 86_400_001))
        assertRefused(Fault.OutOfRange, Field.StaleAfter, content(staleAfterMs = 0))
    }

    @Test
    fun theFirstRefusalInFieldOrderWins() {
        val c = content(title = "", text = "a".repeat(193), staleAfterMs = 0)
        assertRefused(Fault.EmptyTitle, null, c)
    }

    // The wire.

    @Test
    fun aShowIsReadFieldByField() {
        val sent = content(
            title = "Uploading 3 files",
            text = "2 of 3 done",
            chipText = "40%",
            progress = Progress.Determinate(40, 100),
            countdownMs = 600_000,
            lockScreen = LockScreen.UnlessUserHides("Upload"),
            staleAfterMs = 180_000,
        )
        val read = LiveContentModel.readShow(showPayload(7, sent))
        assertEquals(7L, read.id)
        assertEquals("Uploading 3 files", read.content.title)
        assertEquals("2 of 3 done", read.content.text)
        assertEquals("40%", read.content.chipText)
        val progress = read.content.progress as Progress.Determinate
        assertEquals(40L to 100L, progress.value to progress.max)
        assertEquals(600_000L, read.content.countdownMs)
        assertEquals("Upload", (read.content.lockScreen as LockScreen.UnlessUserHides).publicTitle)
        assertEquals(180_000L, read.content.staleAfterMs)
    }

    @Test
    fun overlongUtf8IsRefusedNotRepaired() {
        val bytes = hexBytes("0100000002000000c0800000000000c0d40100")
        try {
            LiveContentModel.readShow(bytes)
            fail("read")
        } catch (e: DecodeException) {
            assertEquals(DecodeException.Kind.BadUtf8, e.kind)
        }
    }

    @Test
    fun anEncodedSurrogateIsRefused() {
        val bytes = hexBytes("0100000003000000eda0800000000000c0d40100")
        try {
            LiveContentModel.readShow(bytes)
            fail("read")
        } catch (e: DecodeException) {
            assertEquals(DecodeException.Kind.BadUtf8, e.kind)
        }
    }

    @Test
    fun shortAndTrailingShowsAreRefused() {
        val good = showPayload(1)
        for (bad in listOf(good.copyOf(good.size - 1), good + byteArrayOf(0), ByteArray(0))) {
            try {
                LiveContentModel.readShow(bad)
                fail("read")
            } catch (e: DecodeException) {
                // refused
            }
        }
    }

    @Test
    fun anEmptyRequestRefusesABody() {
        LiveContentModel.readEmpty(ByteArray(0))
        try {
            LiveContentModel.readEmpty(byteArrayOf(0))
            fail("read")
        } catch (e: DecodeException) {
            assertEquals(DecodeException.Kind.Trailing, e.kind)
        }
    }

    @Test
    fun anEndReadsItsIdOnly() {
        assertEquals(4_294_967_295L, LiveContentModel.readEnd(hexBytes("ffffffff")))
        for (bad in listOf(ByteArray(0), byteArrayOf(1, 0, 0), hexBytes("0100000000"))) {
            try {
                LiveContentModel.readEnd(bad)
                fail("read")
            } catch (e: DecodeException) {
                // refused
            }
        }
    }

    // Timeout and printing.

    @Test
    fun plainContentTimesOutAtStaleTime() {
        assertEquals(120_000L, LiveContentModel.timeoutMs(content()))
        assertEquals(300_000L, LiveContentModel.timeoutMs(content(staleAfterMs = 300_000)))
    }

    @Test
    fun aCountdownTimesOutAfterItsEnd() {
        val c = content(countdownMs = 600_000)
        assertEquals(600_000L + LiveContentModel.COUNTDOWN_GRACE_MS, LiveContentModel.timeoutMs(c))
    }

    @Test
    fun aShortCountdownKeepsTheStaleTime() {
        assertEquals(120_000L, LiveContentModel.timeoutMs(content(countdownMs = 30_000)))
    }

    @Test
    fun theTimeoutStaysWithinTheMaximum() {
        val c = content(countdownMs = 86_400_000, staleAfterMs = 86_400_000)
        assertEquals(86_400_000L + 60_000L, LiveContentModel.timeoutMs(c))
    }

    @Test
    fun printingContentShowsNoText() {
        val c = content(
            title = "SECRET-TITLE",
            text = "SECRET-TEXT",
            chipText = "SECRET-CHIP",
            lockScreen = LockScreen.UnlessUserHides("SECRET-PUBLIC"),
        )
        val printed = c.toString()
        assertFalse(printed.contains("SECRET"))
        assertTrue(printed.contains("12"))
    }

    @Test
    fun aRefusalNamesNoText() {
        val e = refusal { LiveContentModel.check(content(title = "SECRET-" + "a".repeat(100))) }
        assertFalse(e.message!!.contains("SECRET"))
        assertEquals("TooLong(Title)", e.vectorName)
        val empty = refusal { LiveContentModel.check(content(title = "")) }
        assertEquals("EmptyTitle", empty.vectorName)
    }
}
