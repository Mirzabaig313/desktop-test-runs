package dev.framebind.composetwin

import java.util.Locale

enum class ListFilter(val label: String) {
    ALL("All"),
    TODAY("Today"),
    STARRED("Starred"),
    ARCHIVED("Archived");

    fun keeps(id: Int): Boolean = when (this) {
        ALL -> true
        TODAY -> ListData.isToday(id)
        STARRED -> ListData.isStarred(id)
        ARCHIVED -> ListData.isArchived(id)
    }
}

enum class TimeSection(val label: String) {
    TODAY("Today"),
    EARLIER_TODAY("Earlier today"),
    YESTERDAY("Yesterday"),
    OLDER("Older"),
}

object ListData {
    const val ITEMS = 10_000
    const val ITEMS_LABEL = "10,000"
    const val SEARCH_PLACEHOLDER = "Search 10,000 rows"

    const val STEP_MINUTES = 7

    const val FIRST_ROW_MINUTES = 9 * 60 + 41
    const val DAY_MINUTES = 24 * 60

    const val TODAY_WINDOW_MINUTES = 60

    const val STARRED_EVERY = 3
    const val ARCHIVED_EVERY = 5

    const val INITIAL_SHIFT = 11
    private const val LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"

    fun title(id: Int): String = "Row $id"

    fun subtitle(id: Int): String = "Item $id of $ITEMS_LABEL"

    fun initials(id: Int): String {
        val first = (id - 1).coerceAtLeast(0) % LETTERS.length
        val second = (first + INITIAL_SHIFT) % LETTERS.length
        return "${LETTERS[first]}${LETTERS[second]}"
    }

    private fun ageMinutes(id: Int): Int = (id - 1).coerceAtLeast(0) * STEP_MINUTES

    fun day(id: Int): Int {
        val age = ageMinutes(id)
        if (age <= FIRST_ROW_MINUTES) return 0
        return 1 + (age - FIRST_ROW_MINUTES - 1) / DAY_MINUTES
    }

    fun minuteOfDay(id: Int): Int = (FIRST_ROW_MINUTES - ageMinutes(id)).mod(DAY_MINUTES)

    fun timeText(id: Int): String = when (val days = day(id)) {
        0 -> {
            val minutes = minuteOfDay(id)
            String.format(Locale.ROOT, "%02d:%02d", minutes / 60, minutes % 60)
        }
        1 -> "Yesterday"
        else -> "$days days ago"
    }

    fun isToday(id: Int): Boolean = day(id) == 0

    fun isStarred(id: Int): Boolean = id % STARRED_EVERY == 0

    fun isArchived(id: Int): Boolean = id % ARCHIVED_EVERY == 0

    fun timeSection(id: Int): TimeSection = when {
        day(id) == 0 && ageMinutes(id) < TODAY_WINDOW_MINUTES -> TimeSection.TODAY
        day(id) == 0 -> TimeSection.EARLIER_TODAY
        day(id) == 1 -> TimeSection.YESTERDAY
        else -> TimeSection.OLDER
    }

    private const val MAX_TITLE_CHARS = 4 + 10

    fun titleMatches(id: Int, needle: String, buffer: CharArray = CharArray(MAX_TITLE_CHARS)): Boolean {
        if (needle.isEmpty()) return true
        var start = buffer.size
        var rest = id
        do {
            buffer[--start] = '0' + rest % 10
            rest /= 10
        } while (rest != 0)
        buffer[--start] = ' '
        for (letter in "row".reversed()) buffer[--start] = letter
        val length = buffer.size - start
        if (needle.length > length) return false
        for (from in start..buffer.size - needle.length) {
            var at = 0
            while (at < needle.length && buffer[from + at] == needle[at]) at++
            if (at == needle.length) return true
        }
        return false
    }

    fun matchingIds(filter: ListFilter, query: String, deleted: List<Int>): IntArray {
        val kept = IntArray(ITEMS)
        var count = 0
        val buffer = CharArray(MAX_TITLE_CHARS)
        for (id in 1..ITEMS) {
            if (filter.keeps(id) && titleMatches(id, query, buffer) && deleted.binarySearch(id) < 0) {
                kept[count++] = id
            }
        }
        return kept.copyOf(count)
    }
}
