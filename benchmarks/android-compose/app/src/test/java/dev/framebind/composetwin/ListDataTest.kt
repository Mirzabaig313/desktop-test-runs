package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The List page's fixtures against the gallery's: the shared vector table of
 * `crates/framebind-gallery/src/tests/list_data.rs` (`VECTORS`, read here at test time), the
 * constants of `list_data.rs`, and the counts its own tests pin. A row is its number; nothing
 * reads the clock.
 */
class ListDataTest {
    private val data by lazy { FrameworkSource.read("crates/framebind-gallery/src/list_data.rs") }
    private val vectorTests by lazy {
        FrameworkSource.read("crates/framebind-gallery/src/tests/list_data.rs")
    }

    private class Vector(
        val id: Int,
        val title: String,
        val subtitle: String,
        val initials: String,
        val time: String,
        val starred: Boolean,
        val archived: Boolean,
        val section: String,
    )

    /** The `vector(...)` entries of `VECTORS`, in the file's order. */
    private fun vectors(): List<Vector> {
        val entry = Regex(
            """vector\(\s*(\d+),\s*\("([^"]*)",\s*"([^"]*)"\),\s*\("([^"]*)",\s*"([^"]*)"\),""" +
                """\s*\((true|false),\s*(true|false)\),\s*"([^"]*)",?\s*\)""",
        )
        val table = vectorTests.substring(vectorTests.indexOf("const VECTORS:"))
        return entry.findAll(table.substring(0, table.indexOf("];"))).map {
            val g = it.groupValues
            Vector(g[1].toInt(), g[2], g[3], g[4], g[5], g[6] == "true", g[7] == "true", g[8])
        }.toList()
    }

    private fun constant(name: String): Int {
        val found = Regex("""const $name: \w+ = ([^;]+);""").find(data) ?: error("no const $name")
        val parts = found.groupValues[1].split("+").map { term ->
            term.split("*").map { it.trim().replace("_", "").toInt() }.reduce { a, b -> a * b }
        }
        return parts.sum()
    }

    @Test
    fun theVectorTableHasItsTenRows() {
        // An empty parse must not pass the loop below.
        assertEquals(10, vectors().size)
        assertTrue(vectorTests.contains("const VECTORS: [Vector; 10]"))
        assertEquals(listOf(1, 2, 3, 5, 10, 84, 85, 289, 290, 10_000), vectors().map { it.id })
    }

    @Test
    fun theFixturesAreTheGalleryVectors() {
        for (v in vectors()) {
            assertEquals("title of ${v.id}", v.title, ListData.title(v.id))
            assertEquals("subtitle of ${v.id}", v.subtitle, ListData.subtitle(v.id))
            assertEquals("initials of ${v.id}", v.initials, ListData.initials(v.id))
            assertEquals("time of ${v.id}", v.time, ListData.timeText(v.id))
            assertEquals("starred ${v.id}", v.starred, ListData.isStarred(v.id))
            assertEquals("archived ${v.id}", v.archived, ListData.isArchived(v.id))
            assertEquals("section of ${v.id}", v.section, ListData.timeSection(v.id).label)
        }
    }

    @Test
    fun theConstantsAreTheGalleries() {
        assertEquals(constant("ITEMS"), ListData.ITEMS)
        assertEquals(constant("STEP_MINUTES"), ListData.STEP_MINUTES)
        assertEquals(constant("FIRST_ROW_MINUTES"), ListData.FIRST_ROW_MINUTES)
        assertEquals(constant("DAY_MINUTES"), ListData.DAY_MINUTES)
        assertEquals(constant("TODAY_WINDOW_MINUTES"), ListData.TODAY_WINDOW_MINUTES)
        assertEquals(constant("STARRED_EVERY"), ListData.STARRED_EVERY)
        assertEquals(constant("ARCHIVED_EVERY"), ListData.ARCHIVED_EVERY)
        assertEquals(constant("INITIAL_SHIFT"), ListData.INITIAL_SHIFT)
        assertTrue(data.contains("""pub(crate) const ITEMS_LABEL: &str = "${ListData.ITEMS_LABEL}";"""))
    }

    @Test
    fun theFilterLabelsAreTheGalleriesInOrder() {
        for (filter in ListFilter.entries) {
            assertTrue(filter.label, data.contains("Filter::${filter.name.lowercase().replaceFirstChar { it.uppercase() }} => \"${filter.label}\""))
        }
        assertEquals(listOf("All", "Today", "Starred", "Archived"), ListFilter.entries.map { it.label })
        val declared = data.substring(data.indexOf("pub(crate) const ALL: [Filter; 4]"))
        val order = Regex("""Filter::(\w+),""").findAll(declared.substring(0, declared.indexOf("];")))
            .map { it.groupValues[1].uppercase() }.toList()
        assertEquals(ListFilter.entries.map { it.name }, order)
    }

    @Test
    fun theSectionLabelsAreTheGalleries() {
        for (section in TimeSection.entries) {
            assertTrue(section.label, data.contains("\"${section.label}\""))
        }
        assertEquals(
            listOf("Today", "Earlier today", "Yesterday", "Older"),
            TimeSection.entries.map { it.label },
        )
    }

    @Test
    fun theTimeSectionsHaveTheGalleryCounts() {
        val sections = (1..ListData.ITEMS).map { ListData.timeSection(it) }
        // The sections only go back in time as the number grows.
        assertTrue(sections.zipWithNext().all { (a, b) -> a <= b })
        fun count(s: TimeSection) = sections.count { it == s }
        assertEquals(9, count(TimeSection.TODAY))
        assertEquals(75, count(TimeSection.EARLIER_TODAY))
        assertEquals(205, count(TimeSection.YESTERDAY))
        assertEquals(10_000 - 84 - 205, count(TimeSection.OLDER))
        assertEquals(84, (1..ListData.ITEMS).count { ListData.isToday(it) })
    }

    @Test
    fun aRowOnTheFirstDayReadsTheClockAndAnOlderOneTheDay() {
        assertEquals("09:41", ListData.timeText(1))
        assertEquals("00:00", ListData.timeText(84))
        assertEquals("Yesterday", ListData.timeText(85))
        assertEquals("2 days ago", ListData.timeText(290))
        assertEquals("49 days ago", ListData.timeText(10_000))
    }

    @Test
    fun theSecondInitialIsElevenLettersOnAndTheFirstWalksTheAlphabet() {
        assertEquals("AL", ListData.initials(1))
        assertEquals("ZK", ListData.initials(26))
        assertEquals("AL", ListData.initials(27))
    }

    @Test
    fun aTitleMatchIsTheSubstringOfRowNInLowerCase() {
        val needles = listOf("", "row", "row 1", "1", "10", "0", "w 9", "row 10000", "row 100", "x", "9999")
        for (needle in needles) {
            for (id in 1..ListData.ITEMS) {
                assertEquals("$needle in $id", "row $id".contains(needle), ListData.titleMatches(id, needle))
            }
        }
    }

    @Test
    fun theFilterAndTheSearchLeaveTheRowsTheyMatchLessTheDeleted() {
        assertEquals(10_000, ListData.matchingIds(ListFilter.ALL, "", emptyList()).size)
        assertEquals(84, ListData.matchingIds(ListFilter.TODAY, "", emptyList()).size)
        assertEquals(3_333, ListData.matchingIds(ListFilter.STARRED, "", emptyList()).size)
        assertEquals(2_000, ListData.matchingIds(ListFilter.ARCHIVED, "", emptyList()).size)
        val starredWithOne = ListData.matchingIds(ListFilter.STARRED, "1", emptyList())
        assertTrue(starredWithOne.all { it % 3 == 0 && "row $it".contains("1") })
        assertEquals(
            (1..ListData.ITEMS).count { it % 3 == 0 && "row $it".contains("1") },
            starredWithOne.size,
        )
        assertEquals(
            listOf(1, 3, 4),
            ListData.matchingIds(ListFilter.ALL, "", listOf(2, 5)).take(3),
        )
    }
}
