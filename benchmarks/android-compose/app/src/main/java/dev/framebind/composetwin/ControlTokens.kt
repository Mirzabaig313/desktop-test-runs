package dev.framebind.composetwin

// The sizes of the redesign's controls at Soft's `Touch` density, in dp, copied from
// crates/framebind-widgets/src/control_styles.rs (the `TOUCH_*` styles) and from the constants
// of each widget's own file. ControlTokensTest reads those files and fails when a value here
// differs. Plain Kotlin: no android.* or Compose imports, so the JVM tests can read it.

/** `TOUCH_SWITCH` and switch.rs: a 44 x 26 track with a 22 dp knob. */
object SwitchTokens {
    const val TRACK_WIDTH = 44f
    const val TRACK_HEIGHT = 26f
    const val KNOB_WIDTH = 22f
    const val KNOB_INSET = 2f

    /** How much wider the knob grows while pressed. */
    const val PRESS_WIDEN = 4f

    /** The knob's shadow: 1 dp down, sigma 1, zinc 950 at alpha 51. */
    const val KNOB_SHADOW_DY = 1f
    const val KNOB_SHADOW_SIGMA = 1f
    const val KNOB_SHADOW_ALPHA = 51

    /** A disabled switch's opacity, track and knob together. */
    const val DISABLED_OPACITY = 0.45f

    /** The slide's spring: stiffness and damping ratio of `SLIDE`. */
    const val SLIDE_STIFFNESS = 900f
    const val SLIDE_DAMPING_RATIO = 0.85f

    /** The weight of a switch row's title. */
    const val TITLE_WEIGHT = 500
}

/**
 * checkbox.rs, radio.rs and slider/mod.rs. The box's, the ring's, the track's and the thumb's
 * sizes (`TOUCH_CHECKBOX`, `TOUCH_RADIO`, `TOUCH_SLIDER`) are not copied: the twin draws Material's
 * own controls at Material's sizes.
 */
object ChoiceTokens {
    /** The opacity of a control that takes no input, its label included. */
    const val DISABLED_OPACITY = 0.45f
}

/** `TOUCH_LIST` and grouped_list.rs. */
object ListTokens {
    const val ONE_LINE_HEIGHT = 56f
    const val TWO_LINE_HEIGHT = 68f
    const val ROW_PADDING = 16f
    const val TILE_SIZE = 32f
    const val AVATAR_SIZE = 40f
    const val SEPARATOR_INSET = 16f
    const val SECTION_GAP = 24f
    const val LEADING_GAP = 12f
    const val TILE_RADIUS = 9f
    const val TILE_LINE = 1f
    const val HEADER_INSET = 4f
    const val HEADER_GAP = 8f
    const val TRAILING_ICON = 16f
    const val TILE_ICON = 18f
    const val DISABLED_LEADING_OPACITY = 0.5f
    const val TITLE_WEIGHT = 500
}

/** `TOUCH_CHIP` and chip.rs; the disabled opacity is button.rs's. */
object ChipTokens {
    const val HEIGHT = 32f
    const val PADDING = 12f
    const val GAP = 8f
    const val LABEL_SIZE = 14f
    const val ICON = 16f
    const val ICON_GAP = 6f
    const val DISABLED_OPACITY = 0.38f
}

/** `TOUCH_TOP_BAR`: the large title's row. */
object TopBarTokens {
    const val LARGE_HEIGHT = 64f
    const val TITLE_INSET = 20f
}

/** The search field: a text field's height and radius, field/slots.rs's icons. */
object SearchTokens {
    /** `Controls::control_height` at `Touch`. */
    const val HEIGHT = 44f

    /** `RADIUS.m`: the text field's corners. */
    const val RADIUS = 12f
    const val ICON = 18f
    const val DISABLED_OPACITY = 0.38f
}

/** avatar.rs. */
object AvatarTokens {
    const val INITIALS = 14f
    const val SMALL_INITIALS = 11f

    /** An avatar under this side sets the smaller initials. */
    const val SMALL_BELOW = 32f
    const val INITIALS_WEIGHT = 600
    const val CHECK = 16f
}

/** `TOUCH_TAB_BAR` (an attached bar), the style's label defaults and the look's separator width. */
object TabBarTokens {
    const val HEIGHT = 80f
    const val PILL_WIDTH = 56f
    const val PILL_HEIGHT = 30f
    const val ICON = 22f
    const val LABEL_SIZE = 12f
    const val LABEL_WEIGHT = 500

    /** The colour role of the chosen tab's pill (`TabBarStyle::pill_role`). */
    const val PILL_ROLE = "AccentTint"

    /** The line on top of the bar: `Controls::separator_width`. */
    const val LINE = 1f
}
