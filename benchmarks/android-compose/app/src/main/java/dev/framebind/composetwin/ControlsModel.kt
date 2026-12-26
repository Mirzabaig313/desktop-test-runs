package dev.framebind.composetwin

import java.util.Locale
import kotlin.math.roundToInt

// What the Controls page's widgets decide, as the gallery's widgets decide it, in plain Kotlin so
// the JVM tests can read it: the switch knob's place (switch.rs `draw_knob`), the grouped list's
// separators and row fills (grouped_list.rs), the chip's colours (chip.rs), the avatar's initials
// size (avatar.rs), the search field's clear button (field/slots.rs), what a tap does to a checkbox
// (checkbox.rs), and the select-all rule and the slider's line of the gallery's cards.

/** The switch knob's geometry. */
object SwitchGeometry {
    /** The knob's start edge and width, in dp from the track's start. */
    data class Knob(val left: Float, val width: Float)

    /**
     * The knob at [at] (0 off, 1 on). While [pressed] it is [SwitchTokens.PRESS_WIDEN] wider,
     * toward where it is going: the edge it leaves stays.
     */
    fun knob(at: Float, pressed: Boolean): Knob {
        val widen = if (pressed) SwitchTokens.PRESS_WIDEN else 0f
        val off = SwitchTokens.KNOB_INSET
        val on = SwitchTokens.TRACK_WIDTH - SwitchTokens.KNOB_INSET - SwitchTokens.KNOB_WIDTH
        return Knob(off + (on - off) * at - widen * at, SwitchTokens.KNOB_WIDTH + widen)
    }
}

/** What a row starts with. */
enum class Leading { NONE, TILE, AVATAR }

/** A row's fill by state; no fill at rest. */
enum class RowFill { NONE, FILL_PRESSED, ACCENT_TINT, ACCENT_TINT_STRONG }

/** The grouped list's measures and fills. */
object ListGeometry {
    /** Where the text of a row with [leading] starts, in dp from its edge: where a separator above it starts. */
    fun separatorStart(leading: Leading): Float {
        val slot = when (leading) {
            Leading.NONE -> return ListTokens.SEPARATOR_INSET
            Leading.TILE -> ListTokens.TILE_SIZE
            Leading.AVATAR -> ListTokens.AVATAR_SIZE
        }
        return ListTokens.ROW_PADDING + slot + ListTokens.LEADING_GAP
    }

    fun rowHeight(twoLines: Boolean): Float =
        if (twoLines) ListTokens.TWO_LINE_HEIGHT else ListTokens.ONE_LINE_HEIGHT

    fun rowFill(selected: Boolean, pressed: Boolean): RowFill = when {
        selected && pressed -> RowFill.ACCENT_TINT_STRONG
        selected -> RowFill.ACCENT_TINT
        pressed -> RowFill.FILL_PRESSED
        else -> RowFill.NONE
    }
}

/** A chip's fill. */
enum class ChipFill { CHIP_ON, FILL_PRESSED, SURFACE }

/** A chip's label colour. */
enum class ChipLabel { ON_CHIP_ON, ON_SURFACE, ON_SURFACE_FAINT }

/** The chip's colours by state; [usable] is a tap handler and an enabled chip. */
object ChipLook {
    fun fill(chosen: Boolean, pressed: Boolean, usable: Boolean): ChipFill = when {
        chosen -> ChipFill.CHIP_ON
        pressed && usable -> ChipFill.FILL_PRESSED
        else -> ChipFill.SURFACE
    }

    fun label(chosen: Boolean, usable: Boolean): ChipLabel = when {
        chosen -> ChipLabel.ON_CHIP_ON
        usable -> ChipLabel.ON_SURFACE
        else -> ChipLabel.ON_SURFACE_FAINT
    }

    /** Only a chosen chip that cannot be used fades as a whole; an unchosen one fades its label. */
    fun opacity(chosen: Boolean, usable: Boolean): Float =
        if (chosen && !usable) ChipTokens.DISABLED_OPACITY else 1f
}

/** What a checkbox shows. */
enum class CheckState {
    OFF, ON, MIXED;

    /** The state after a tap: an empty or a partly checked box becomes checked. */
    fun tapped(): CheckState = if (this == ON) OFF else ON

    companion object {
        fun of(checked: Boolean): CheckState = if (checked) ON else OFF
    }
}

/** The checkbox card's three items under "All reminders", as `reminders` in checkbox/mod.rs. */
data class Reminders(val items: List<Boolean> = listOf(true, false, false)) {
    /** "All reminders": checked when all items are, partly checked when some are. */
    fun all(): CheckState = when (items.count { it }) {
        0 -> CheckState.OFF
        items.size -> CheckState.ON
        else -> CheckState.MIXED
    }

    /** A tap on "All reminders" checks or clears every item. */
    fun tapAll(): Reminders {
        val next = all().tapped() == CheckState.ON
        return Reminders(items.map { next })
    }

    /** Item [index] becomes [checked]; the others stay. */
    fun set(index: Int, checked: Boolean): Reminders =
        Reminders(items.mapIndexed { i, item -> if (i == index) checked else item })
}

object SliderLook {
    /** The line under the continuous slider. */
    fun valueText(value: Float): String = String.format(Locale.ROOT, "Value %.2f", value)

    /** Compose's `steps` for a slider from [min] to [max] by [step]: the values between the ends. */
    fun stepsBetween(min: Float, max: Float, step: Float): Int = ((max - min) / step).roundToInt() - 1
}

object AvatarLook {
    /** The initials' size for an avatar of [side] dp. */
    fun initialsSize(side: Float): Float =
        if (side < AvatarTokens.SMALL_BELOW) AvatarTokens.SMALL_INITIALS else AvatarTokens.INITIALS
}

object SearchLook {
    /** The clear button is built only while the field holds text. */
    fun showsClear(text: String): Boolean = text.isNotEmpty()
}

/** A tab's icon or label colour. */
enum class TabColor { PRIMARY, ON_SURFACE, ON_SURFACE_MUTED }

/** The attached tab bar's colours by choice, `tab_color` in tab_bar.rs (the label is under the pill). */
object TabBarLook {
    fun icon(chosen: Boolean): TabColor = if (chosen) TabColor.PRIMARY else TabColor.ON_SURFACE_MUTED

    fun label(chosen: Boolean): TabColor =
        if (chosen) TabColor.ON_SURFACE else TabColor.ON_SURFACE_MUTED
}

/** The top bar card's count of taps on its four bar buttons. */
data class TopBarTaps(val taps: Int = 0) {
    /** A tap on any of the bar buttons counts one. */
    fun tapped(): TopBarTaps = copy(taps = taps + 1)

    /** The card's line under its header. */
    fun text(): String = "Bar buttons tapped: $taps"
}

/** The tab bar card's state: the chosen tab and whether the bar is hidden, as in `tab_bar_card`. */
data class TabBarState(val selected: Int = 0, val hidden: Boolean = false) {
    /** A tap on tab [index] chooses it. */
    fun open(index: Int): TabBarState = copy(selected = index)

    /** The button hides a shown bar and shows a hidden one; the choice stays. */
    fun toggled(): TabBarState = copy(hidden = !hidden)

    /** The card's line, which counts from one. */
    fun openText(): String = "Open tab: ${selected + 1}"
}
