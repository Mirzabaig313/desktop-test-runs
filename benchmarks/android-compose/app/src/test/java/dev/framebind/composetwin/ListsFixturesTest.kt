package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Lists page's fixtures and texts against the gallery's: the constants of
 * `crates/framebind-gallery/src/lists/`, and the shared vectors of its test
 * `src/tests/lists_page/data.rs`, which come from a derivation of their own. Both are read at test
 * time.
 */
class ListsFixturesTest {
    private val data by lazy { gallery("lists/data.rs") }
    private val vectors by lazy { gallery("tests/lists_page/data.rs") }

    private fun gallery(file: String): String =
        FrameworkSource.read("crates/framebind-gallery/src/$file")

    /** The number of `const NAME: <type> = 10_000;` or `= 2.0;` in [source]. */
    private fun number(source: String, name: String): Float {
        val found = Regex("""const $name: \w+ = ([\d_.]+);""").find(source)
        return (found ?: error("no const $name")).groupValues[1].replace("_", "").toFloat()
    }

    /** The text of `const NAME: &str = "...";` in [source]. */
    private fun words(source: String, name: String): String {
        val found = Regex("""const $name: &str = "([^"]*)";""").find(source)
        return (found ?: error("no const $name")).groupValues[1]
    }

    /** The body of the gallery's test [name], to the next test. */
    private fun vectorTest(name: String): String {
        val start = vectors.indexOf("fn $name()")
        check(start >= 0) { "no test $name" }
        val end = vectors.indexOf("\n}\n", start)
        return vectors.substring(start, end)
    }

    /** The flat index of headers and rows, each entry as the gallery's vectors write it. */
    private fun entries(): List<String> = ListsFixtures.HOURS.flatMap { hour ->
        val rows = hour.firstRow until hour.firstRow + hour.rows
        listOf("header(${hour.day}, ${hour.hour})") + rows.map { "Row($it)" }
    }

    @Test
    fun notesMatchTheGalleryFixture() {
        assertEquals(number(data, "NOTES").toInt(), ListsFixtures.NOTES)
        val table = FrameworkSource.statement(data, "NOTE_SENTENCES")
        val sentences = Regex("\"([^\"]*)\"").findAll(table).map { it.groupValues[1] }.toList()
        assertEquals(3, sentences.size)
        assertEquals(sentences, ListsFixtures.NOTE_SENTENCES)
        assertTrue(data.contains("format!(\"Note {n}\")"))
        assertEquals("Note 1", ListsFixtures.noteTitle(1))
        // How many sentences each note of the gallery's vectors has.
        val names = listOf("first", "second", "third")
        val cases = Regex("""\(([\d_]+), &\[([a-z, ]*)]\[\.\.]\)""")
            .findAll(vectorTest("note_fixture_sentences_cycle_by_four")).toList()
        assertEquals(10, cases.size)
        for (case in cases) {
            val n = case.groupValues[1].replace("_", "").toInt()
            val said = case.groupValues[2].split(", ").filter { it.isNotEmpty() }
            val want = said.joinToString(" ") { sentences[names.indexOf(it)] }
            assertEquals("note $n", want, ListsFixtures.noteBody(n))
        }
    }

    @Test
    fun tilesMatchTheGalleryFixture() {
        assertEquals(number(data, "TILES").toInt(), ListsFixtures.TILES)
        assertTrue(data.contains("format!(\"Tile {n}\")"))
        assertEquals("Tile 1", ListsFixtures.tileLabel(1))
        val cases = Regex("""\(([\d_]+), ColorRole::Tile(\w+)\)""")
            .findAll(vectorTest("tile_fixture_picks_four_roles")).toList()
        assertEquals(8, cases.size)
        for (case in cases) {
            val n = case.groupValues[1].replace("_", "").toInt()
            val color = ListsFixtures.tileColor(n).name
            assertEquals("tile $n", case.groupValues[2].uppercase(), color)
        }
    }

    @Test
    fun hourHeadersMatchTheGalleryFixture() {
        val test = vectorTest("section_index_maps_headers_and_rows")
        val entries = entries()
        assertTrue(test.contains("assert_eq!(section_count(), 1_167);"))
        assertEquals(1_167, ListsFixtures.HOURS.size)
        assertTrue(test.contains("assert_eq!(section_entry_count(), 11_167);"))
        assertEquals(11_167, entries.size)
        val cases = Regex("""\(([\d_]+), (?:SectionEntry::)?(header\(\d+, \d+\)|Row\([\d_]+\))\)""")
            .findAll(test).toList()
        assertEquals(15, cases.size)
        for (case in cases) {
            val index = case.groupValues[1].replace("_", "").toInt()
            assertEquals("entry $index", case.groupValues[2].replace("_", ""), entries[index])
        }
        val headers = Regex("""section_header_text\((\d+), (\d+)\), "([^"]*)"""")
            .findAll(test).toList()
        assertEquals(5, headers.size)
        for (header in headers) {
            val (day, hour, text) = header.destructured
            assertEquals(text, ListsFixtures.headerText(day.toInt(), hour.toInt()))
        }
    }

    @Test
    fun theHoursHoldEveryRowOnce() {
        var next = 1
        for (hour in ListsFixtures.HOURS) {
            assertEquals(next, hour.firstRow)
            assertTrue(hour.rows in 1..9)
            for (id in next until next + hour.rows) {
                assertEquals("day of $id", hour.day, ListData.day(id))
                assertEquals("hour of $id", hour.hour, ListData.minuteOfDay(id) / 60)
            }
            next += hour.rows
        }
        assertEquals(ListData.ITEMS + 1, next)
    }

    @Test
    fun theScreensSayTheGalleryTexts() {
        val mixed = gallery("lists/mixed.rs")
        assertEquals(words(mixed, "LABEL"), ListsLook.MIXED_TITLE)
        assertEquals(number(mixed, "JUMP_NOTE").toInt(), ListsLook.JUMP_NOTE)
        assertTrue(mixed.contains("button(\"${ListsLook.JUMP_LABEL}\")"))
        assertTrue(mixed.contains("button(\"${ListsLook.TOP_LABEL}\")"))
        assertEquals(number(mixed, "TITLE_WEIGHT").toInt(), ListTokens.TITLE_WEIGHT)

        val grid = gallery("lists/grid.rs")
        assertEquals(words(grid, "LABEL"), ListsLook.GRID_TITLE)
        assertEquals(number(grid, "COLUMNS").toInt(), ListsLook.GRID_COLUMNS)
        assertEquals(number(grid, "GAP_DP"), ListsLook.GRID_GAP_DP, 0f)

        val sections = gallery("lists/sections.rs")
        assertEquals(words(sections, "LABEL"), ListsLook.SECTIONS_TITLE)
        assertEquals(number(sections, "HEADER_DP"), ListsLook.HEADER_DP, 0f)
    }

    @Test
    fun refreshCountTextMatchesTheGallery() {
        val refresh = gallery("lists/refresh.rs")
        assertEquals(words(refresh, "LABEL"), ListsLook.REFRESH_TITLE)
        assertTrue(refresh.contains("button(\"${ListsLook.REFRESH_NOW}\")"))
        assertEquals(number(refresh, "REFRESH_DEMO_MS").toLong(), ListsLook.REFRESH_DEMO_MS)
        val count = Regex("""format!\("(Refreshed \{} times)"""").find(refresh)
        assertEquals(count?.groupValues?.get(1)?.replace("{}", "2"), ListsLook.refreshCount(2))
    }
}
