package dev.framebind.composetwin

import java.util.Locale

object ListsFixtures {
    const val NOTES = 10_000

    val NOTE_SENTENCES = listOf(
        "A short line to start with.",
        "A second sentence adds a little more to read.",
        "The third one is longer, so on a narrow phone the text wraps onto a second line.",
    )

    fun noteTitle(n: Int): String = "Note $n"

    fun noteBody(n: Int): String =
        NOTE_SENTENCES.take(n % (NOTE_SENTENCES.size + 1)).joinToString(" ")

    const val TILES = 10_000

    val TILE_COLORS =
        listOf(TileColor.BLUE, TileColor.ORANGE, TileColor.PURPLE, TileColor.INDIGO)

    fun tileLabel(n: Int): String = "Tile $n"

    fun tileColor(n: Int): TileColor = TILE_COLORS[n % TILE_COLORS.size]

    data class Hour(val day: Int, val hour: Int, val firstRow: Int, val rows: Int)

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

    fun headerText(day: Int, hour: Int): String {
        val clock = String.format(Locale.ROOT, "%02d:00", hour)
        return when (day) {
            0 -> "Today, $clock"
            1 -> "Yesterday, $clock"
            else -> "$day days ago, $clock"
        }
    }
}

object ListsLook {
    const val MIXED_TITLE = "Mixed heights"
    const val JUMP_NOTE = 5_000
    const val JUMP_LABEL = "Jump to 5,000"
    const val TOP_LABEL = "Back to top"

    const val REFRESH_TITLE = "Pull to refresh"
    const val REFRESH_NOW = "Refresh now"

    const val REFRESH_DEMO_MS = 1_500L

    fun refreshCount(ended: Int): String = "Refreshed $ended times"

    const val GRID_TITLE = "Grid"
    const val GRID_COLUMNS = 3
    const val GRID_GAP_DP = 2f

    const val SECTIONS_TITLE = "Sections"

    const val HEADER_DP = 32f
}
