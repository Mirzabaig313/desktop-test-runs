package dev.framebind.composetwin

import dev.framebind.composetwin.FrameworkSource.f32
import dev.framebind.composetwin.FrameworkSource.newArgs
import dev.framebind.composetwin.FrameworkSource.read
import dev.framebind.composetwin.FrameworkSource.statement
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The sizes of the new controls (`ControlTokens.kt`) against the files they are copied from:
 * `control_styles.rs` for the `TOUCH_*` styles, and the constants of each widget's own file.
 */
class ControlTokensTest {
    private val styles by lazy { read("crates/framebind-widgets/src/control_styles.rs") }
    private val switch by lazy { read("crates/framebind-widgets/src/switch.rs") }
    private val list by lazy { read("crates/framebind-widgets/src/grouped_list.rs") }
    private val chip by lazy { read("crates/framebind-widgets/src/chip.rs") }
    private val avatar by lazy { read("crates/framebind-widgets/src/avatar.rs") }
    private val button by lazy { read("crates/framebind-widgets/src/button.rs") }
    private val slots by lazy { read("crates/framebind-widgets/src/field/slots.rs") }
    private val controls by lazy { read("crates/framebind-widgets/src/controls.rs") }

    @Test
    fun switchSizesMatchTouchSwitch() {
        val args = newArgs(statement(styles, "TOUCH_SWITCH"))
        assertEquals(
            listOf(
                SwitchTokens.TRACK_WIDTH, SwitchTokens.TRACK_HEIGHT, SwitchTokens.KNOB_WIDTH,
                SwitchTokens.KNOB_INSET, SwitchTokens.PRESS_WIDEN,
            ),
            args,
        )
        val shadow = Regex("""ShadowStyle::new\(([\d.]+), ([\d.]+), Rgba\(9, 9, 11, (\d+)\)\)""")
            .find(statement(styles, "KNOB_SHADOW")) ?: error("no knob shadow")
        assertEquals(SwitchTokens.KNOB_SHADOW_DY, shadow.groupValues[1].toFloat(), 0f)
        assertEquals(SwitchTokens.KNOB_SHADOW_SIGMA, shadow.groupValues[2].toFloat(), 0f)
        assertEquals(SwitchTokens.KNOB_SHADOW_ALPHA, shadow.groupValues[3].toInt())
    }

    @Test
    fun switchMotionAndOpacityMatchSwitchRs() {
        assertEquals(SwitchTokens.DISABLED_OPACITY, f32(switch, "DISABLED_OPACITY"), 0f)
        val slide = Regex("""const SLIDE: SpringConfig = SpringConfig::new\(([\d.]+), ([\d.]+)\)""")
            .find(switch) ?: error("no SLIDE")
        assertEquals(SwitchTokens.SLIDE_STIFFNESS, slide.groupValues[1].toFloat(), 0f)
        assertEquals(SwitchTokens.SLIDE_DAMPING_RATIO, slide.groupValues[2].toFloat(), 0f)
        assertEquals(SwitchTokens.TITLE_WEIGHT.toFloat(), f32Int(switch, "TITLE_WEIGHT"), 0f)
    }

    @Test
    fun choiceControlsFadeAsTheGallerysDo() {
        for (file in listOf("checkbox.rs", "radio.rs", "slider/mod.rs")) {
            val source = read("crates/framebind-widgets/src/$file")
            assertEquals(file, ChoiceTokens.DISABLED_OPACITY, f32(source, "DISABLED_OPACITY"), 0f)
        }
    }

    @Test
    fun listSizesMatchTouchList() {
        val statement = statement(styles, "TOUCH_LIST")
        assertEquals(
            listOf(
                ListTokens.ONE_LINE_HEIGHT, ListTokens.TWO_LINE_HEIGHT, ListTokens.ROW_PADDING,
                ListTokens.TILE_SIZE, ListTokens.AVATAR_SIZE, ListTokens.SEPARATOR_INSET,
                ListTokens.SECTION_GAP,
            ),
            newArgs(statement),
        )
        val gap = Regex("""with_leading_gap\(([\d.]+)\)""").find(statement) ?: error("no gap")
        assertEquals(ListTokens.LEADING_GAP, gap.groupValues[1].toFloat(), 0f)
        val tile = Regex("""with_tile\(([\d.]+), Some\(\(([\d.]+), ColorRole::Separator""")
            .find(statement) ?: error("no tile")
        assertEquals(ListTokens.TILE_RADIUS, tile.groupValues[1].toFloat(), 0f)
        assertEquals(ListTokens.TILE_LINE, tile.groupValues[2].toFloat(), 0f)
    }

    @Test
    fun listConstantsMatchGroupedListRs() {
        assertEquals(ListTokens.HEADER_INSET, f32(list, "HEADER_INSET_DP"), 0f)
        assertEquals(ListTokens.HEADER_GAP, f32(list, "HEADER_GAP_DP"), 0f)
        assertEquals(ListTokens.TRAILING_ICON, f32(list, "TRAILING_ICON_DP"), 0f)
        assertEquals(ListTokens.TILE_ICON, f32(list, "TILE_ICON_DP"), 0f)
        assertEquals(ListTokens.DISABLED_LEADING_OPACITY, f32(list, "DISABLED_LEADING_OPACITY"), 0f)
        assertEquals(ListTokens.TITLE_WEIGHT.toFloat(), f32Int(list, "MEDIUM_WEIGHT"), 0f)
    }

    @Test
    fun chipSizesMatchTouchChip() {
        assertEquals(
            listOf(ChipTokens.HEIGHT, ChipTokens.PADDING, ChipTokens.GAP, ChipTokens.LABEL_SIZE),
            newArgs(statement(styles, "TOUCH_CHIP")),
        )
        assertEquals(ChipTokens.ICON, f32(chip, "ICON_DP"), 0f)
        assertEquals(ChipTokens.ICON_GAP, f32(chip, "ICON_GAP_DP"), 0f)
        assertEquals(ChipTokens.DISABLED_OPACITY, f32(button, "DISABLED_OPACITY"), 0f)
    }

    @Test
    fun topBarMatchesTouchTopBar() {
        val args = newArgs(statement(styles, "TOUCH_TOP_BAR"))
        assertEquals(TopBarTokens.LARGE_HEIGHT, args[1], 0f)
        assertEquals(TopBarTokens.TITLE_INSET, args[3], 0f)
    }

    @Test
    fun searchFieldMatchesTheTouchControls() {
        // `Controls::new(min_target, control_height, ...)`: the field is `control_height` tall.
        val args = Regex("""TOUCH_CONTROLS: Controls = Controls::new\(([^)]*)\)""").find(controls)
            ?.groupValues?.get(1)?.split(",")?.map { it.trim() } ?: error("no TOUCH_CONTROLS")
        assertEquals(SearchTokens.HEIGHT, args[1].toFloat(), 0f)
        assertEquals(SearchTokens.ICON, f32(slots, "ICON_DP"), 0f)
        // A search field is a text field: its radius is `RADIUS.m`, the box fades as a disabled
        // button does.
        val radius = Regex("""RADIUS_TOUCH: Radius = Radius::new\(([^)]*)\)""")
            .find(read("crates/framebind-widgets/src/soft.rs")) ?: error("no RADIUS_TOUCH")
        assertEquals(
            SearchTokens.RADIUS,
            radius.groupValues[1].split(",")[1].trim().toFloat(),
            0f,
        )
        assertEquals(SearchTokens.DISABLED_OPACITY, f32(button, "DISABLED_OPACITY"), 0f)
    }

    @Test
    fun avatarMatchesAvatarRs() {
        assertEquals(AvatarTokens.INITIALS, f32(avatar, "INITIALS_DP"), 0f)
        assertEquals(AvatarTokens.SMALL_INITIALS, f32(avatar, "SMALL_INITIALS_DP"), 0f)
        assertEquals(AvatarTokens.SMALL_BELOW, f32(avatar, "SMALL_BELOW_DP"), 0f)
        assertEquals(AvatarTokens.CHECK, f32(avatar, "CHECK_DP"), 0f)
        assertEquals(AvatarTokens.INITIALS_WEIGHT.toFloat(), f32Int(avatar, "INITIALS_WEIGHT"), 0f)
    }

    @Test
    fun tabBarMatchesTouchTabBar() {
        // `TabBarStyle::new(height, item_width, pill_width, pill_height, icon_size, bottom_inset,
        // side_inset)`: an attached bar has no inset and Soft draws the label under the pill.
        val args = newArgs(statement(styles, "TOUCH_TAB_BAR"))
        assertEquals(TabBarTokens.HEIGHT, args[0], 0f)
        assertEquals(TabBarTokens.PILL_WIDTH, args[2], 0f)
        assertEquals(TabBarTokens.PILL_HEIGHT, args[3], 0f)
        assertEquals(TabBarTokens.ICON, args[4], 0f)
        assertEquals(0f, args[5], 0f)
        assertEquals(0f, args[6], 0f)
    }

    @Test
    fun tabBarLabelAndLineMatchTheStyleDefaults() {
        assertEquals(TabBarTokens.LABEL_SIZE, f32Field(styles, "label_size"), 0f)
        assertEquals(TabBarTokens.LABEL_WEIGHT.toFloat(), f32Field(styles, "label_weight"), 0f)
        assertTrue(styles.contains("pill_role: ColorRole::${TabBarTokens.PILL_ROLE},"))
        assertTrue(styles.contains("label_in_pill: false,"))
        // The top line is `Controls::separator_width`, the fifth argument of `TOUCH_CONTROLS`.
        val args = Regex("""TOUCH_CONTROLS: Controls = Controls::new\(([^)]*)\)""").find(controls)
            ?.groupValues?.get(1)?.split(",")?.map { it.trim() } ?: error("no TOUCH_CONTROLS")
        assertEquals(TabBarTokens.LINE, args[4].toFloat(), 0f)
    }

    /** A struct literal's `name: 12.0,` or `name: 500,`. */
    private fun f32Field(source: String, name: String): Float {
        val found = Regex("""\b$name: ([\d.]+),""").find(source) ?: error("no field $name")
        return found.groupValues[1].toFloat()
    }

    /** A `const NAME: u16 = 500;`. */
    private fun f32Int(source: String, name: String): Float {
        val found = Regex("""const $name: u16 = (\d+);""").find(source) ?: error("no const $name")
        return found.groupValues[1].toFloat()
    }
}
