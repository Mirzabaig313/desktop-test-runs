package dev.framebind.composetwin

/**
 * The Controls page's cards and the texts they show, as the gallery's Controls section has them
 * (crates/framebind-gallery/src/control_states/). ControlsFixturesTest reads those files and fails
 * when a header, a text, a filter, a tab or the card order differs. Plain Kotlin, so the JVM
 * tests can read it.
 */
object ControlsFixtures {
    /** A card: its gallery file, its header's title and status, and the texts it shows. */
    class Card(
        val file: String,
        val title: String,
        val status: String,
        val texts: List<String>,
    )

    val FILTERS = listOf("All", "Today", "Starred", "Archived")

    /** The switch card's four switches: label, on at the start, enabled. */
    val SWITCH_STATES = listOf(
        Triple("Off", false, true),
        Triple("On", true, true),
        Triple("Disabled off", false, false),
        Triple("Disabled on", true, false),
    )

    /** The tab bar card's tabs: label and icon, as `tab_bar/mod.rs` builds them. */
    val TAB_BAR_TABS = listOf(
        "Home" to Lucide.HOUSE,
        "Pages" to Lucide.LAYOUT_GRID,
        "Fields" to Lucide.TEXT_CURSOR_INPUT,
        "Lab" to Lucide.FLASK_CONICAL,
    )

    /** The checkbox card's state rows: label, state at the start, enabled. */
    val CHECKBOX_STATES = listOf(
        Triple("Unchecked", CheckState.OFF, true),
        Triple("Checked", CheckState.ON, true),
        Triple("Partly checked", CheckState.MIXED, true),
        Triple("Disabled, unchecked", CheckState.OFF, false),
        Triple("Disabled, checked", CheckState.ON, false),
    )

    /** The items under "All reminders". */
    val REMINDERS = listOf("Morning", "Noon", "Evening")

    /**
     * One group of the radio card, as `Group` in `radio/mod.rs`: its name for accessibility
     * services, the caption above it, its labels, the index chosen at the start, the index of the
     * radio that takes no input, and whether the group takes input.
     */
    data class RadioCase(
        val name: String,
        val note: String,
        val labels: List<String>,
        val first: Int?,
        val disabled: Int?,
        val enabled: Boolean,
    )

    val RADIO_GROUPS = listOf(
        RadioCase("Colour", "None chosen", listOf("Red", "Green", "Blue"), null, null, true),
        RadioCase("Repeat", "The second chosen", listOf("Daily", "Weekly", "Monthly"), 1, null, true),
        RadioCase("Travel by", "One radio disabled", listOf("Walk", "Cycle", "Drive"), 0, 1, true),
        RadioCase("Size", "The whole group disabled", listOf("Small", "Medium", "Large"), 1, null, false),
    )

    /** The slider card's values at the start; "Rating" goes from 0 to [RATING_MAX] by [RATING_STEP]. */
    const val VOLUME = 0.4f
    const val RATING = 3f
    const val RATING_MAX = 10f
    const val RATING_STEP = 1f
    const val BRIGHTNESS = 0.6f

    const val TOKENS_TITLE = "New tokens"
    const val TOKENS_STATUS = "type and colour roles"
    const val DISPLAY_TEXT = "Display, a page's title"
    const val NUMBER_FIGURE = "1,284"
    const val NUMBER_TEXT = "Number, a large figure"
    const val ICON_TEXT = "Icon, then faint text"

    val CARDS = listOf(
        Card(
            "tokens.rs", TOKENS_TITLE, TOKENS_STATUS,
            listOf(
                DISPLAY_TEXT, NUMBER_FIGURE, NUMBER_TEXT, "Blue tile", "Orange tile",
                "Purple tile", "Indigo tile", "Green tile", "Selected", "Strong tint", "Pressed",
                "Chip on", "Switch on", "Switch off", ICON_TEXT,
            ),
        ),
        Card(
            "top_bar/mod.rs", "Top bar", "standard and large",
            listOf(
                "Standard", "Details", "Standard, a subtitle and two buttons", "Inbox", "3 unread",
                "Refresh", "Large title", "Gallery", "Large title, a subtitle and two buttons",
                "9 pages and 2 plugins", "Search", "More",
            ),
        ),
        Card(
            "switch/mod.rs", "Switch", "tap it, or Tab and Space",
            listOf(
                "Off", "On", "Disabled off", "Disabled on", "Reduce motion",
                "Shorter, simpler transitions", "Wi-Fi",
                "A press widens the knob; Tab shows the focus ring.",
            ),
        ),
        Card(
            "chip/mod.rs", "Chips", "one choice of four",
            listOf(
                "Filter", "Rest, chosen, with an icon, disabled", "Rest", "Chosen", "Favourites",
                "Disabled",
            ) + FILTERS,
        ),
        Card(
            "avatar/mod.rs", "Avatar", "tap the first row",
            listOf(
                "People", "Ana Brown", "Tap to select", "AB", "Ben Cole", "At rest", "BC",
                "Cy Diaz", "Always selected", "CD", "DE", "Dana Evans, selected",
                "A labelled avatar is an image for a screen reader.",
            ),
        ),
        Card(
            "grouped_list/mod.rs", "Grouped list", "tap a row, or Tab and Enter",
            listOf(
                "States", "Rest", "Tile, subtitle, value, chevron", "Selectable",
                "A tap chooses it", "Plain text", "No tap, no focus stop", "Disabled",
                "Faint text, no tap", "4", "With a switch", "Reduce motion",
                "Shorter, simpler transitions", "Theme", "System",
                "A press fills the row; Tab shows the focus ring.",
            ),
        ),
        Card(
            "search_field/mod.rs", "Search field", "empty, with text, disabled",
            listOf(
                "Empty", "Search rows", "Search 10,000 rows", "With text, the clear button shows",
                "Row 4", "Search again", "Disabled", "Search off", "Search is off",
            ),
        ),
        Card(
            "tab_bar/mod.rs", "Tab bar", "four tabs",
            listOf(
                "Home", "Pages", "Fields", "Lab", "Hidden while the keyboard is up",
                "Hide or show the bar",
            ),
        ),
        Card(
            "checkbox/mod.rs", "Checkbox", "tap it, or Tab and Space",
            CHECKBOX_STATES.map { it.first } +
                listOf("Box only", "The box alone, named for services", "All reminders") + REMINDERS,
        ),
        Card(
            "radio/mod.rs", "Radio", "tap it, or Tab and the arrows",
            RADIO_GROUPS.flatMap { listOf(it.name, it.note) + it.labels },
        ),
        Card(
            "slider/mod.rs", "Slider", "drag it, or Tab and the arrows",
            listOf(
                "Continuous", "Volume", "Stepped, 0 to 10 by 1", "Rating", "Disabled", "Brightness",
            ),
        ),
    )
}
