package dev.framebind.composetwin

/** The five system colours an icon tile may take, in the order the pages take them. */
enum class TileColor { BLUE, ORANGE, PURPLE, INDIGO, GREEN }

/**
 * The gallery's pages as its Home and Pages screens list them (`Page` in crates/framebind-gallery/
 * src/lib.rs): the same twelve in the same order, with the same titles, subtitles, icons and
 * figures. Only the List is built in the twin ([opens]); a row of any other page does nothing, as
 * the twin's Home has always done. PageTableTest reads lib.rs and fails when a row differs. Plain
 * Kotlin, so the JVM tests can read it.
 */
enum class GalleryPage(
    val title: String,
    val subtitle: String,
    val icon: IconPaths,
    /** The screen the page's row pushes, or null for a page this app does not build. */
    val opens: Screen? = null,
) {
    LIST("List", "10,000 rows", Lucide.LIST, Screen.LIST),
    LISTS("Lists", "Mixed rows, grids, sections", Lucide.LAYOUT_GRID),
    GESTURES("Gestures", "Tap, drag, fling", Lucide.HAND),
    MOTION("Motion", "Springs and tweens", Lucide.AUDIO_WAVEFORM),
    TEXT("Text", "Shaping and wrapping", Lucide.TYPE),
    FIELDS("Fields", "Input and secrets", Lucide.TEXT_CURSOR_INPUT),
    PLUGINS("Plugins", "Demo and live updates", Lucide.PLUG),
    DRAWING("Drawing", "Canvas, charts and icons", Lucide.PENCIL),
    WIDGETS("Widgets", "Controls and dialogs", Lucide.LAYERS),
    LAB("Lab", "The renderer's scene set", Lucide.FLASK_CONICAL),
    DESKTOP("Desktop", "Menus, tooltips, shortcuts", Lucide.MENU),
    IMAGES("Images", "Photos, avatars, illustrations", Lucide.IMAGE);

    /** The colour of the icon's tile: the five system colours in turn, in the order of the pages. */
    val tile: TileColor get() = TileColor.entries[ordinal % TileColor.entries.size]

    /** The figure at the end of the page's row, for the pages that have one. */
    val count: String?
        get() = when (this) {
            LIST -> ListData.ITEMS_LABEL
            PLUGINS -> PLUGIN_COUNT.toString()
            else -> null
        }

    companion object {
        /** The plugins the gallery's Plugins page drives: the demo and the Live Updates plugin. */
        const val PLUGIN_COUNT = 2

        /** The line under the Home title. */
        fun subtitleLine(): String = "${entries.size} pages and $PLUGIN_COUNT plugins"
    }
}

/** What the Home screen is made of, in the order the gallery's `home::screen` lists it. */
enum class HomeSection { SUBTITLE, COUNTER, THEME, PAGES, ROOM }

/** The texts of the Home and Pages screens (home.rs, pages.rs). */
object HomeText {
    const val TITLE = "Gallery"
    const val COUNTER_TITLE = "Counter"
    const val COUNTER_CAPTION = "A signal, no rebuild"
    const val ADD_ONE = "Add one"
    const val RESET = "Reset"
    const val THEME_TITLE = "Theme"
    const val THEME_LABEL = "Theme choice"
    const val REDUCE_MOTION = "Reduce motion"
    const val REDUCE_MOTION_HINT = "Shorter, simpler transitions"
    const val PAGES_TITLE = "Pages"
    const val PAGES_PAGE_TITLE = "Pages"

    /** The theme choices in the order the segmented control shows them. */
    val THEME_NAMES = listOf("System", "Light", "Dark")
}
