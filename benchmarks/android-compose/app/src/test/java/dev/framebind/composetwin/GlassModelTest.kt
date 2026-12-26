package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The glass page's numbers against the Glass look's own sources, and its list of entries. */
class GlassModelTest {
    private val tokens by lazy { FrameworkSource.read("crates/framebind-look-glass/src/tokens.rs") }
    private val glass by lazy { FrameworkSource.read("crates/framebind-look-glass/src/model/mod.rs") }
    private val tabBar by lazy { FrameworkSource.read("crates/framebind-widgets/src/tab_bar.rs") }
    private val list by lazy { FrameworkSource.read("crates/framebind-gallery/src/list_glass.rs") }

    /** The arguments of the last call of [call] in [source]: `Touch`'s, after `Compact`'s. */
    private fun lastArgs(source: String, call: String): List<Float> {
        val at = source.lastIndexOf(call)
        check(at >= 0) { "no $call" }
        val args = source.substring(at + call.length, source.indexOf(")", at))
        return args.split(",").map { it.trim().toFloat() }
    }

    @Test
    fun theBarIsAsLargeAsTheGallerys() {
        val bar = FrameworkSource.newArgs(FrameworkSource.statement(tokens, "TAB_BAR"))
        val twin = listOf(
            GlassTokens.BAR_HEIGHT, 0f, 0f, GlassTokens.PILL_HEIGHT, GlassTokens.ICON,
            GlassTokens.BAR_BOTTOM, GlassTokens.BAR_SIDE,
        )
        assertEquals(bar, twin)
        assertTrue(tokens.contains(".with_label(${GlassTokens.LABEL_SIZE}, SEMIBOLD)"))
        assertEquals(FrameworkSource.f32(tabBar, "FLOATING_TAB_DP"), GlassTokens.TAB_WIDTH, 0f)
        assertEquals(FrameworkSource.f32(tabBar, "MAX_FLOATING_BAR_DP"), GlassTokens.BAR_MAX_WIDTH, 0f)
        assertEquals(360f, GlassModel.barWidth(4, 0.9f), 0f)
        assertEquals(450f, GlassModel.barWidth(4, 1.25f), 0f)
        assertEquals(480f, GlassModel.barWidth(4, 2f), 0f)
    }

    @Test
    fun theBlurIsAsWideAsTheGallerys() {
        val small = FrameworkSource.statement(glass, "DARK_SMALL")
        assertTrue(small.contains("blur_dp: ${GlassTokens.BLUR_SIGMA},"))
        // Light takes dark's: it names no blur of its own.
        val light = FrameworkSource.statement(glass, "LIGHT_SMALL")
        assertTrue(light.contains("..DARK_SMALL") && !light.contains("blur_dp"))
        val radius = GlassModel.blurRadius(52f)
        assertEquals(52f, 0.57735f * radius + 0.5f, 0.001f)
        assertEquals(0f, GlassModel.blurRadius(0f), 0f)
    }

    @Test
    fun theRowsAreAsLargeAsTheGallerys() {
        val style = lastArgs(tokens, "ListStyle::new(")
        assertEquals(style[1], GlassTokens.ROW_HEIGHT, 0f)
        assertEquals(style[2], GlassTokens.ROW_PADDING, 0f)
        assertEquals(style[4], GlassTokens.AVATAR_SIZE, 0f)
        assertEquals(lastArgs(tokens, "Radius::new(")[2], GlassTokens.GROUP_RADIUS, 0f)
        assertEquals(FrameworkSource.f32(list, "HEADER_INSET_DP"), GlassTokens.HEADER_INSET, 0f)
        assertEquals(FrameworkSource.f32(list, "HEADER_GAP_DP"), GlassTokens.HEADER_GAP, 0f)
    }

    @Test
    fun everyGroupStartsWithItsHeader() {
        val entries = GlassEntries(ListModel().visible())
        assertEquals(ListData.ITEMS + 4, entries.size)
        val headers = (0 until entries.size).filter { entries.header(it) != null }
        assertEquals(TimeSection.entries.toList(), headers.map { entries.header(it) })
        assertEquals(0, headers.first())
        // Nine rows are less than an hour old, seven minutes apart.
        assertEquals(10, headers[1])
        assertEquals(1, entries.row(1))
        assertNull(entries.header(1))
        for (at in headers) {
            assertTrue(entries.isFirst(at + 1))
            if (at > 0) assertTrue(entries.isLast(at - 1))
        }
        assertTrue(entries.isLast(entries.size - 1))
        assertEquals(false, entries.isFirst(2) || entries.isLast(2))
        val keys = (0 until entries.size).map { entries.key(it) }
        assertEquals(entries.size, keys.toSet().size)
    }

    @Test
    fun aGroupWithNoRowHasNoHeader() {
        val today = (1..9).fold(ListModel()) { model, id -> model.delete(id) }
        val entries = GlassEntries(today.visible())
        assertEquals(TimeSection.EARLIER_TODAY, entries.header(0))
        assertEquals(10, entries.row(1))
        assertEquals(0, GlassEntries(IntArray(0)).size)
    }
}
