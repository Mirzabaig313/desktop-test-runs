package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The decisions the Controls page's widgets make, as the gallery's widgets make them. */
class ControlsModelTest {
    // The switch's knob, `draw_knob` in switch.rs: 2 dp from the track's start when off, 2 dp
    // from its end when on, 4 dp wider while pressed toward where it is going.
    @Test
    fun theKnobRestsAtTheInsetOffAndAtTheOtherEndOn() {
        assertEquals(SwitchGeometry.Knob(left = 2f, width = 22f), SwitchGeometry.knob(0f, false))
        assertEquals(SwitchGeometry.Knob(left = 20f, width = 22f), SwitchGeometry.knob(1f, false))
    }

    @Test
    fun aPressedKnobIsWiderAndKeepsTheEdgeItLeaves() {
        // Off and pressed: the start edge stays at 2, the end edge moves out by 4.
        assertEquals(SwitchGeometry.Knob(left = 2f, width = 26f), SwitchGeometry.knob(0f, true))
        // On and pressed: the end edge stays at 42 (44 - 2), the start edge moves out by 4.
        assertEquals(SwitchGeometry.Knob(left = 16f, width = 26f), SwitchGeometry.knob(1f, true))
    }

    @Test
    fun theKnobMovesLinearlyBetweenTheEnds() {
        assertEquals(11f, SwitchGeometry.knob(0.5f, false).left, 0.0001f)
    }

    // The grouped list, `text_start` and the row's fill in grouped_list.rs.
    @Test
    fun aSeparatorStartsAtTheTextOfTheRowBelow() {
        assertEquals(16f, ListGeometry.separatorStart(Leading.NONE), 0f)
        assertEquals(60f, ListGeometry.separatorStart(Leading.TILE), 0f)
        assertEquals(68f, ListGeometry.separatorStart(Leading.AVATAR), 0f)
    }

    @Test
    fun aRowIsAsTallAsItsLines() {
        assertEquals(56f, ListGeometry.rowHeight(twoLines = false), 0f)
        assertEquals(68f, ListGeometry.rowHeight(twoLines = true), 0f)
    }

    @Test
    fun aRowFillFollowsSelectionThenPress() {
        assertEquals(RowFill.NONE, ListGeometry.rowFill(selected = false, pressed = false))
        assertEquals(RowFill.FILL_PRESSED, ListGeometry.rowFill(selected = false, pressed = true))
        assertEquals(RowFill.ACCENT_TINT, ListGeometry.rowFill(selected = true, pressed = false))
        assertEquals(
            RowFill.ACCENT_TINT_STRONG,
            ListGeometry.rowFill(selected = true, pressed = true),
        )
    }

    // The chip, `label_color` and `bind_visual` in chip.rs.
    @Test
    fun aChosenChipTakesTheChipOnColours() {
        assertEquals(ChipFill.CHIP_ON, ChipLook.fill(chosen = true, pressed = false, usable = true))
        assertEquals(ChipLabel.ON_CHIP_ON, ChipLook.label(chosen = true, usable = true))
        assertEquals(ChipLabel.ON_CHIP_ON, ChipLook.label(chosen = true, usable = false))
    }

    @Test
    fun anUnchosenChipRestsOnSurfaceAndFillsWhenPressed() {
        assertEquals(ChipFill.SURFACE, ChipLook.fill(chosen = false, pressed = false, usable = true))
        assertEquals(
            ChipFill.FILL_PRESSED,
            ChipLook.fill(chosen = false, pressed = true, usable = true),
        )
        assertEquals(ChipLabel.ON_SURFACE, ChipLook.label(chosen = false, usable = true))
    }

    @Test
    fun aChipThatCannotBeUsedShowsNoPressAndFadesItsLabelOrItself() {
        assertEquals(
            ChipFill.SURFACE,
            ChipLook.fill(chosen = false, pressed = true, usable = false),
        )
        assertEquals(ChipLabel.ON_SURFACE_FAINT, ChipLook.label(chosen = false, usable = false))
        // An unchosen chip fades through its label; a chosen one, which has no faint label,
        // fades as a whole.
        assertEquals(1f, ChipLook.opacity(chosen = false, usable = false), 0f)
        assertEquals(0.38f, ChipLook.opacity(chosen = true, usable = false), 0f)
        assertEquals(1f, ChipLook.opacity(chosen = true, usable = true), 0f)
    }

    // The checkbox, `wire_input` in checkbox.rs: a tap checks an empty or a mixed box.
    @Test
    fun aTapChecksAnEmptyOrPartlyCheckedBoxAndClearsACheckedOne() {
        val source = FrameworkSource.read("crates/framebind-widgets/src/checkbox.rs")
        assertTrue(source.contains("let next = mixed() || !toggled();"))
        assertEquals(CheckState.ON, CheckState.OFF.tapped())
        assertEquals(CheckState.ON, CheckState.MIXED.tapped())
        assertEquals(CheckState.OFF, CheckState.ON.tapped())
    }

    // "All reminders", `reminders` in control_states/checkbox/mod.rs.
    @Test
    fun allRemindersStartsAndFollowsItsItemsByTheGallerysRule() {
        val source = FrameworkSource.read(
            "crates/framebind-gallery/src/control_states/checkbox/mod.rs",
        )
        val start = Regex("""let items = \[([^\]]*)];""").find(source) ?: error("no items")
        val items = Regex("""signal\((true|false)\)""").findAll(start.groupValues[1])
            .map { it.groupValues[1].toBoolean() }.toList()
        assertEquals(items, Reminders().items)
        assertTrue(source.contains(".toggled(move || checked() == items.len())"))
        assertTrue(source.contains(".mixed(move || (1..items.len()).contains(&checked()))"))
        assertTrue(source.contains("items.iter().for_each(|item| item.set(next))"))

        assertEquals(CheckState.OFF, Reminders(listOf(false, false, false)).all())
        assertEquals(CheckState.MIXED, Reminders(listOf(true, false, false)).all())
        assertEquals(CheckState.MIXED, Reminders(listOf(true, false, true)).all())
        assertEquals(CheckState.ON, Reminders(listOf(true, true, true)).all())
    }

    /** The steps of the gallery's test `all_reminders_follows_its_three_items`. */
    @Test
    fun allRemindersChecksThenClearsAllThree() {
        val checked = Reminders().tapAll()
        assertEquals(listOf(true, true, true), checked.items)
        val cleared = checked.tapAll()
        assertEquals(listOf(false, false, false), cleared.items)
        val one = cleared.set(1, true)
        assertEquals(listOf(false, true, false), one.items)
        assertEquals(CheckState.MIXED, one.all())
    }

    // The slider card's line, `slider_card` in control_states/slider/mod.rs.
    @Test
    fun theSliderLineHasTwoDecimals() {
        val source = FrameworkSource.read(
            "crates/framebind-gallery/src/control_states/slider/mod.rs",
        )
        assertTrue(source.contains("""format!("Value {:.2}", volume.get())"""))
        assertEquals("Value 0.40", SliderLook.valueText(0.4f))
        assertEquals("Value 1.00", SliderLook.valueText(1f))
    }

    @Test
    fun aSteppedSliderCountsTheValuesBetweenItsEnds() {
        // Compose's `steps` leaves out both ends: 0 to 10 by 1 has nine values between them.
        assertEquals(9, SliderLook.stepsBetween(0f, 10f, 1f))
        assertEquals(0, SliderLook.stepsBetween(0f, 1f, 1f))
    }

    // The avatar, `build_initials` in avatar.rs.
    @Test
    fun anAvatarUnder32DpSetsSmallerInitials() {
        assertEquals(14f, AvatarLook.initialsSize(40f), 0f)
        assertEquals(14f, AvatarLook.initialsSize(32f), 0f)
        assertEquals(11f, AvatarLook.initialsSize(22f), 0f)
    }

    // The search field's clear button, `build_clear` in field/slots.rs.
    @Test
    fun theClearButtonShowsOnlyWhileThereIsText() {
        assertFalse(SearchLook.showsClear(""))
        assertTrue(SearchLook.showsClear("Row 4"))
        assertTrue(SearchLook.showsClear(" "))
    }

    // The tab bar, `tab_color` in tab_bar.rs (an attached bar, the label under the pill).
    @Test
    fun aChosenTabHasAPrimaryIconAndAnOnSurfaceLabel() {
        assertEquals(TabColor.PRIMARY, TabBarLook.icon(chosen = true))
        assertEquals(TabColor.ON_SURFACE, TabBarLook.label(chosen = true))
    }

    @Test
    fun otherTabsRestInTheMutedColour() {
        assertEquals(TabColor.ON_SURFACE_MUTED, TabBarLook.icon(chosen = false))
        assertEquals(TabColor.ON_SURFACE_MUTED, TabBarLook.label(chosen = false))
    }

    // The tab bar card's state, `tab_bar_card` in control_states/tab_bar/mod.rs.
    @Test
    fun openingATabChoosesItAndTheTextCountsFromOne() {
        val start = TabBarState()
        assertEquals("Open tab: 1", start.openText())
        val third = start.open(2)
        assertEquals(2, third.selected)
        assertEquals("Open tab: 3", third.openText())
    }

    @Test
    fun theButtonHidesAndShowsTheBarAndTheChoiceStays() {
        val chosen = TabBarState().open(3)
        val hidden = chosen.toggled()
        assertTrue(hidden.hidden)
        assertEquals(3, hidden.selected)
        val shown = hidden.toggled()
        assertFalse(shown.hidden)
        assertEquals(3, shown.selected)
    }
}
