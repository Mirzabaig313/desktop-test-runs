package dev.framebind.composetwin

enum class TileColor { BLUE, ORANGE, PURPLE, INDIGO, GREEN }

enum class GalleryPage(
    val title: String,
    val subtitle: String,
    val icon: IconPaths,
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

    val tile: TileColor get() = TileColor.entries[ordinal % TileColor.entries.size]

    val count: String?
        get() = when (this) {
            LIST -> ListData.ITEMS_LABEL
            PLUGINS -> PLUGIN_COUNT.toString()
            else -> null
        }

    companion object {
        const val PLUGIN_COUNT = 7

        fun subtitleLine(): String = "${entries.size} pages and $PLUGIN_COUNT plugins"
    }
}

enum class HomeSection { SUBTITLE, COUNTER, THEME, PAGES, ROOM }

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

    val THEME_NAMES = listOf("System", "Light", "Dark")
}
