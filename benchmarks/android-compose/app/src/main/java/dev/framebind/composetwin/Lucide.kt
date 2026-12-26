package dev.framebind.composetwin

/** An icon's name and its SVG path data, as the gallery's `IconData` holds them. */
class IconPaths(val name: String, val paths: List<String>)

/**
 * The Lucide icons the Controls page and the redesigned pages draw, copied from crates/framebind-widgets/src/icons/
 * mod.rs (generated from Lucide 1.73.0, ISC licence). The twin has no icon library, and none is
 * added: `LucideIcon.kt` builds a Compose `ImageVector` from these paths. LucideIconsTest reads
 * `icons/mod.rs` and fails when a path differs. Plain Kotlin, so the JVM tests can read it.
 */
object Lucide {
    /** Every icon is drawn on a 24 x 24 view box with a 2 unit round stroke. */
    const val VIEWBOX = 24f
    const val STROKE_WIDTH = 2f

    val ARROW_LEFT = IconPaths("arrow-left", listOf("m12 19-7-7 7-7", "M19 12H5"))
    val AUDIO_WAVEFORM = IconPaths(
        "audio-waveform",
        listOf(
            "M2 13a2 2 0 0 0 2-2V7a2 2 0 0 1 4 0v13a2 2 0 0 0 4 0V4a2 2 0 0 1 4 0v13a2 2 0 0 0 4 0v-4a2 2 0 0 1 2-2",
        ),
    )
    val CHECK = IconPaths("check", listOf("M20 6 9 17l-5-5"))
    val CHEVRON_RIGHT = IconPaths("chevron-right", listOf("m9 18 6-6-6-6"))
    val ELLIPSIS = IconPaths(
        "ellipsis",
        listOf(
            "M11 12A1 1 0 0 1 13 12A1 1 0 0 1 11 12Z",
            "M18 12A1 1 0 0 1 20 12A1 1 0 0 1 18 12Z",
            "M4 12A1 1 0 0 1 6 12A1 1 0 0 1 4 12Z",
        ),
    )
    val FLASK_CONICAL = IconPaths(
        "flask-conical",
        listOf(
            "M14 2v6a2 2 0 0 0 .245.96l5.51 10.08A2 2 0 0 1 18 22H6a2 2 0 0 1-1.755-2.96l5.51-10.08A2 2 0 0 0 10 8V2",
            "M6.453 15h11.094",
            "M8.5 2h7",
        ),
    )
    val HAND = IconPaths(
        "hand",
        listOf(
            "M18 11V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2",
            "M14 10V4a2 2 0 0 0-2-2a2 2 0 0 0-2 2v2",
            "M10 10.5V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2v8",
            "M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15",
        ),
    )
    val HOUSE = IconPaths(
        "house",
        listOf(
            "M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8",
            "M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
        ),
    )
    val LAYOUT_GRID = IconPaths(
        "layout-grid",
        listOf(
            "M4 3H9A1 1 0 0 1 10 4V9A1 1 0 0 1 9 10H4A1 1 0 0 1 3 9V4A1 1 0 0 1 4 3Z",
            "M15 3H20A1 1 0 0 1 21 4V9A1 1 0 0 1 20 10H15A1 1 0 0 1 14 9V4A1 1 0 0 1 15 3Z",
            "M15 14H20A1 1 0 0 1 21 15V20A1 1 0 0 1 20 21H15A1 1 0 0 1 14 20V15A1 1 0 0 1 15 14Z",
            "M4 14H9A1 1 0 0 1 10 15V20A1 1 0 0 1 9 21H4A1 1 0 0 1 3 20V15A1 1 0 0 1 4 14Z",
        ),
    )
    val IMAGE = IconPaths(
        "image",
        listOf(
            "M5 3H19A2 2 0 0 1 21 5V19A2 2 0 0 1 19 21H5A2 2 0 0 1 3 19V5A2 2 0 0 1 5 3Z",
            "M7 9A2 2 0 0 1 11 9A2 2 0 0 1 7 9Z",
            "m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21",
        ),
    )
    val LAYERS = IconPaths(
        "layers",
        listOf(
            "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z",
            "M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12",
            "M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17",
        ),
    )
    val LIST = IconPaths(
        "list",
        listOf("M3 5h.01", "M3 12h.01", "M3 19h.01", "M8 5h13", "M8 12h13", "M8 19h13"),
    )
    val MENU = IconPaths("menu", listOf("M4 5h16", "M4 12h16", "M4 19h16"))
    val PENCIL = IconPaths(
        "pencil",
        listOf(
            "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z",
            "m15 5 4 4",
        ),
    )
    val PLUG = IconPaths(
        "plug",
        listOf(
            "M12 22v-5",
            "M15 8V2",
            "M17 8a1 1 0 0 1 1 1v4a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1z",
            "M9 8V2",
        ),
    )
    val REFRESH_CW = IconPaths(
        "refresh-cw",
        listOf(
            "M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8",
            "M21 3v5h-5",
            "M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16",
            "M8 16H3v5",
        ),
    )
    val SEARCH = IconPaths(
        "search",
        listOf("m21 21-4.34-4.34", "M3 11A8 8 0 0 1 19 11A8 8 0 0 1 3 11Z"),
    )
    val SETTINGS = IconPaths(
        "settings",
        listOf(
            "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915",
            "M9 12A3 3 0 0 1 15 12A3 3 0 0 1 9 12Z",
        ),
    )
    val STAR = IconPaths(
        "star",
        listOf(
            "M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z",
        ),
    )
    val TEXT_CURSOR_INPUT = IconPaths(
        "text-cursor-input",
        listOf(
            "M12 20h-1a2 2 0 0 1-2-2 2 2 0 0 1-2 2H6",
            "M13 8h7a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2h-7",
            "M5 16H4a2 2 0 0 1-2-2v-4a2 2 0 0 1 2-2h1",
            "M6 4h1a2 2 0 0 1 2 2 2 2 0 0 1 2-2h1",
            "M9 6v12",
        ),
    )
    val TYPE = IconPaths(
        "type",
        listOf("M12 4v16", "M4 7V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v2", "M9 20h6"),
    )
    val X = IconPaths("x", listOf("M18 6 6 18", "m6 6 12 12"))

    val ALL = listOf(
        ARROW_LEFT, AUDIO_WAVEFORM, CHECK, CHEVRON_RIGHT, ELLIPSIS, FLASK_CONICAL, HAND, HOUSE,
        IMAGE,
        LAYERS, LAYOUT_GRID, LIST, MENU, PENCIL, PLUG, REFRESH_CW, SEARCH, SETTINGS, STAR,
        TEXT_CURSOR_INPUT, TYPE, X,
    )
}
