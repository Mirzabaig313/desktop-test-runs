package dev.framebind.composetwin

import java.util.Locale

/** What the filter chips choose, in the order the chips show them (`Filter` in list_data.rs). */
enum class ListFilter(val label: String) {
    ALL("All"),
    TODAY("Today"),
    STARRED("Starred"),
    ARCHIVED("Archived");

    /** Whether row [id] is one this filter keeps. */
    fun keeps(id: Int): Boolean = when (this) {
        ALL -> true
        TODAY -> ListData.isToday(id)
        STARRED -> ListData.isStarred(id)
        ARCHIVED -> ListData.isArchived(id)
    }
}

/** The group a row's time falls in; they go back in time as the number grows. */
enum class TimeSection(val label: String) {
    TODAY("Today"),
    EARLIER_TODAY("Earlier today"),
    YESTERDAY("Yesterday"),
    OLDER("Older"),
}

/**
 * The List page's rows (crates/framebind-gallery/src/list_data.rs): 10,000 of them, none stored.
 * A row is its number, and everything the page shows about it is a function of that number:
 * nothing reads the clock, so every build, every test and the gallery show the same rows.
 * ListDataTest compares the fixtures with the gallery's vector table and constants. Plain Kotlin,
 * so the JVM tests can read it.
 */
object ListData {
    const val ITEMS = 10_000
    const val ITEMS_LABEL = "10,000"
    const val SEARCH_PLACEHOLDER = "Search 10,000 rows"

    /** How many minutes older each row is than the one above it. */
    const val STEP_MINUTES = 7

    /** The first row's time, in minutes after midnight: 09:41. */
    const val FIRST_ROW_MINUTES = 9 * 60 + 41
    const val DAY_MINUTES = 24 * 60

    /** How far back the section "Today" goes, in minutes. */
    const val TODAY_WINDOW_MINUTES = 60

    /** Every third row is starred, every fifth archived. */
    const val STARRED_EVERY = 3
    const val ARCHIVED_EVERY = 5

    /** How far the second initial is from the first in the alphabet. */
    const val INITIAL_SHIFT = 11
    private const val LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"

    fun title(id: Int): String = "Row $id"

    fun subtitle(id: Int): String = "Item $id of $ITEMS_LABEL"

    /** Two letters from the number: the first walks the alphabet, the second is 11 letters on. */
    fun initials(id: Int): String {
        val first = (id - 1).coerceAtLeast(0) % LETTERS.length
        val second = (first + INITIAL_SHIFT) % LETTERS.length
        return "${LETTERS[first]}${LETTERS[second]}"
    }

    private fun ageMinutes(id: Int): Int = (id - 1).coerceAtLeast(0) * STEP_MINUTES

    /** How many days before the first row's day row [id] is: 0 for the first day. */
    fun day(id: Int): Int {
        val age = ageMinutes(id)
        if (age <= FIRST_ROW_MINUTES) return 0
        return 1 + (age - FIRST_ROW_MINUTES - 1) / DAY_MINUTES
    }

    /** The minutes after midnight of row [id]'s clock time, on whichever day it falls: 09:41 is 581. */
    fun minuteOfDay(id: Int): Int = (FIRST_ROW_MINUTES - ageMinutes(id)).mod(DAY_MINUTES)

    /** The time at the end of the row: the clock on the first day, then "Yesterday" and "N days ago". */
    fun timeText(id: Int): String = when (val days = day(id)) {
        0 -> {
            val minutes = minuteOfDay(id)
            String.format(Locale.ROOT, "%02d:%02d", minutes / 60, minutes % 60)
        }
        1 -> "Yesterday"
        else -> "$days days ago"
    }

    /** Whether row [id] falls on the first day, which the chip "Today" keeps. */
    fun isToday(id: Int): Boolean = day(id) == 0

    fun isStarred(id: Int): Boolean = id % STARRED_EVERY == 0

    fun isArchived(id: Int): Boolean = id % ARCHIVED_EVERY == 0

    fun timeSection(id: Int): TimeSection = when {
        day(id) == 0 && ageMinutes(id) < TODAY_WINDOW_MINUTES -> TimeSection.TODAY
        day(id) == 0 -> TimeSection.EARLIER_TODAY
        day(id) == 1 -> TimeSection.YESTERDAY
        else -> TimeSection.OLDER
    }

    /** The longest title "row N" can be: the word, a space and the digits of an Int. */
    private const val MAX_TITLE_CHARS = 4 + 10

    /**
     * Whether the title "Row N" holds [needle], which is lower case: the case of the title does
     * not matter. The title is written into a buffer once, so a search over every row allocates
     * nothing per row.
     */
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

    /**
     * The numbers of the rows that [filter] keeps and whose title holds [query] (lower case), less
     * the numbers in [deleted] (sorted), in the order of the list.
     */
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
