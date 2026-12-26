package dev.framebind.composetwin

import java.util.Locale

/**
 * The fixtures of the Lists page's screens (crates/framebind-gallery/src/lists/data.rs): all pure
 * functions of a number, so the gallery and the twin show the same content. ListsFixturesTest reads
 * the gallery's files and its shared vectors and fails when one differs. Plain Kotlin, so the JVM
 * tests can read it.
 */
object ListsFixtures {
    /** How many notes the Mixed heights screen has. */
    const val NOTES = 10_000

    /** The sentences a note draws from: the first `n % 4` of them, so a note has 0 to 3. */
    val NOTE_SENTENCES = listOf(
        "A short line to start with.",
        "A second sentence adds a little more to read.",
        "The third one is longer, so on a narrow phone the text wraps onto a second line.",
    )

    fun noteTitle(n: Int): String = "Note $n"

    /** The text under note [n]'s title: its sentences with a space between, empty with none. */
    fun noteBody(n: Int): String =
        NOTE_SENTENCES.take(n % (NOTE_SENTENCES.size + 1)).joinToString(" ")

    /** How many tiles the Grid screen has. */
    const val TILES = 10_000

    /** The fills a tile takes, by its number modulo 4. */
    val TILE_COLORS =
        listOf(TileColor.BLUE, TileColor.ORANGE, TileColor.PURPLE, TileColor.INDIGO)

    fun tileLabel(n: Int): String = "Tile $n"

    fun tileColor(n: Int): TileColor = TILE_COLORS[n % TILE_COLORS.size]

    /**
     * An hour that rows fall in: the [day] back from the first row's day (0 is the first), the
     * [hour] from 0 to 23, the number of its [firstRow] and how many [rows] it holds.
     */
    data class Hour(val day: Int, val hour: Int, val firstRow: Int, val rows: Int)

    /** The hours of the List page's rows, in the order of the rows, grouped once. */
    val HOURS: List<Hour> by lazy {
        val hours = mutableListOf<Hour>()
        var first = 1
        for (id in 1..ListData.ITEMS) {
            if (id == ListData.ITEMS || !sameHour(id, id + 1)) {
                hours += Hour(ListData.day(id), hourOf(id), first, id - first + 1)
                first = id + 1
            }
        }
        hours
    }

    private fun hourOf(id: Int): Int = ListData.minuteOfDay(id) / 60

    private fun sameHour(a: Int, b: Int): Boolean =
        ListData.day(a) == ListData.day(b) && hourOf(a) == hourOf(b)

    /** The header of an hour: "Today, 09:00", "Yesterday, 23:00" or "N days ago, 14:00". */
    fun headerText(day: Int, hour: Int): String {
        val clock = String.format(Locale.ROOT, "%02d:00", hour)
        return when (day) {
            0 -> "Today, $clock"
            1 -> "Yesterday, $clock"
            else -> "$day days ago, $clock"
        }
    }
}

/** The texts and sizes of the Lists page's screens (mixed.rs, refresh.rs, grid.rs, sections.rs). */
object ListsLook {
    const val MIXED_TITLE = "Mixed heights"
    const val JUMP_NOTE = 5_000
    const val JUMP_LABEL = "Jump to 5,000"
    const val TOP_LABEL = "Back to top"

    const val REFRESH_TITLE = "Pull to refresh"
    const val REFRESH_NOW = "Refresh now"

    /** How long a refresh lasts, in ms: it loads nothing. */
    const val REFRESH_DEMO_MS = 1_500L

    fun refreshCount(ended: Int): String = "Refreshed $ended times"

    const val GRID_TITLE = "Grid"
    const val GRID_COLUMNS = 3
    const val GRID_GAP_DP = 2f

    const val SECTIONS_TITLE = "Sections"

    /** The least height of an hour's header; a larger font makes it taller. */
    const val HEADER_DP = 32f
}
