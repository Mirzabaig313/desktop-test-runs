package dev.framebind.composetwin

import java.util.Locale
import kotlin.math.roundToInt

object SwitchGeometry {
    data class Knob(val left: Float, val width: Float)

    fun knob(at: Float, pressed: Boolean): Knob {
        val widen = if (pressed) SwitchTokens.PRESS_WIDEN else 0f
        val off = SwitchTokens.KNOB_INSET
        val on = SwitchTokens.TRACK_WIDTH - SwitchTokens.KNOB_INSET - SwitchTokens.KNOB_WIDTH
        return Knob(off + (on - off) * at - widen * at, SwitchTokens.KNOB_WIDTH + widen)
    }
}

enum class Leading { NONE, TILE, AVATAR }

enum class RowFill { NONE, FILL_PRESSED, ACCENT_TINT, ACCENT_TINT_STRONG }

object ListGeometry {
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

enum class ChipFill { CHIP_ON, FILL_PRESSED, SURFACE }

enum class ChipLabel { ON_CHIP_ON, ON_SURFACE, ON_SURFACE_FAINT }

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

    fun opacity(chosen: Boolean, usable: Boolean): Float =
        if (chosen && !usable) ChipTokens.DISABLED_OPACITY else 1f
}

enum class CheckState {
    OFF, ON, MIXED;

    fun tapped(): CheckState = if (this == ON) OFF else ON

    companion object {
        fun of(checked: Boolean): CheckState = if (checked) ON else OFF
    }
}

data class Reminders(val items: List<Boolean> = listOf(true, false, false)) {
    fun all(): CheckState = when (items.count { it }) {
        0 -> CheckState.OFF
        items.size -> CheckState.ON
        else -> CheckState.MIXED
    }

    fun tapAll(): Reminders {
        val next = all().tapped() == CheckState.ON
        return Reminders(items.map { next })
    }

    fun set(index: Int, checked: Boolean): Reminders =
        Reminders(items.mapIndexed { i, item -> if (i == index) checked else item })
}

object SliderLook {
    fun valueText(value: Float): String = String.format(Locale.ROOT, "Value %.2f", value)

    fun stepsBetween(min: Float, max: Float, step: Float): Int = ((max - min) / step).roundToInt() - 1
}

object AvatarLook {
    fun initialsSize(side: Float): Float =
        if (side < AvatarTokens.SMALL_BELOW) AvatarTokens.SMALL_INITIALS else AvatarTokens.INITIALS
}

object SearchLook {
    fun showsClear(text: String): Boolean = text.isNotEmpty()
}

enum class TabColor { PRIMARY, ON_SURFACE, ON_SURFACE_MUTED }

object TabBarLook {
    fun icon(chosen: Boolean): TabColor = if (chosen) TabColor.PRIMARY else TabColor.ON_SURFACE_MUTED

    fun label(chosen: Boolean): TabColor =
        if (chosen) TabColor.ON_SURFACE else TabColor.ON_SURFACE_MUTED
}

data class TopBarTaps(val taps: Int = 0) {
    fun tapped(): TopBarTaps = copy(taps = taps + 1)

    fun text(): String = "Bar buttons tapped: $taps"
}

data class TabBarState(val selected: Int = 0, val hidden: Boolean = false) {
    fun open(index: Int): TabBarState = copy(selected = index)

    fun toggled(): TabBarState = copy(hidden = !hidden)

    fun openText(): String = "Open tab: ${selected + 1}"
}
