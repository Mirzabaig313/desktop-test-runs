package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The page table of the Home and Pages screens against the gallery's `Page` (`lib.rs`) and its
 * Home and Pages trees (`home.rs`, `pages.rs`): the same twelve pages in the same order, with the
 * same titles, subtitles, icons, tile colours and figures, and the same texts around them.
 */
class PageTableTest {
    private val lib by lazy { FrameworkSource.read("crates/framebind-gallery/src/lib.rs") }
    private val home by lazy { FrameworkSource.read("crates/framebind-gallery/src/home.rs") }
    private val pages by lazy { FrameworkSource.read("crates/framebind-gallery/src/pages.rs") }
    private val plugins by lazy { FrameworkSource.read("crates/framebind-gallery/src/plugins/mod.rs") }

    /** The body of `fn <name>(self)` inside `impl Page`, to its closing brace. */
    private fun body(name: String): String {
        val start = lib.indexOf("    fn $name(self)")
        check(start >= 0) { "no fn $name" }
        return lib.substring(start, lib.indexOf("\n    }\n", start))
    }

    private fun arms(name: String): Map<String, String> =
        Regex("""Page::(\w+) => ("[^"]*"|[^,]+),""").findAll(body(name)).associate { it.groupValues[1] to it.groupValues[2] }

    private fun page(rustName: String) = GalleryPage.valueOf(rustName.uppercase())

    @Test
    fun theTableIsThePageAllInTheSameOrder() {
        val all = lib.substring(lib.indexOf("const ALL: [Page; 12]"))
        val order = Regex("""Page::(\w+),""").findAll(all.substring(0, all.indexOf("];"))).map { it.groupValues[1] }.toList()
        assertEquals(12, order.size)
        assertEquals(order.map { page(it) }, GalleryPage.entries)
    }

    @Test
    fun titlesAndSubtitlesAreTheGalleries() {
        val titles = arms("title")
        val subtitles = arms("subtitle")
        assertEquals(12, titles.size)
        assertEquals(12, subtitles.size)
        for ((rust, text) in titles) assertEquals("\"${page(rust).title}\"", text)
        for ((rust, text) in subtitles) assertEquals("\"${page(rust).subtitle}\"", text)
    }

    @Test
    fun theIconsAreTheGalleriesLucideIcons() {
        val icons = arms("icon")
        assertEquals(12, icons.size)
        for ((rust, constant) in icons) {
            val name = constant.removePrefix("icons::").lowercase().replace('_', '-')
            assertEquals(rust, name, page(rust).icon.name)
            assertTrue(name, page(rust).icon in Lucide.ALL)
        }
    }

    @Test
    fun theTilesAreTheFiveColoursInTurnInTheOrderOfThePages() {
        val declared = lib.substring(lib.indexOf("const TILES: [ColorRole; 5]"))
        val roles = Regex("""ColorRole::Tile(\w+),""").findAll(declared.substring(0, declared.indexOf("];")))
            .map { it.groupValues[1].uppercase() }.toList()
        assertEquals(TileColor.entries.map { it.name }, roles)
        assertTrue(lib.contains("TILES[self.index() % TILES.len()]"))
        GalleryPage.entries.forEachIndexed { index, page ->
            assertEquals(TileColor.entries[index % 5], page.tile)
        }
    }

    @Test
    fun onlyTheListAndThePluginsHaveAFigure() {
        val figures = arms("count").filterKeys { it != "_" }
        assertEquals(setOf("List", "Plugins"), figures.keys)
        assertTrue(figures.getValue("List").contains("ITEMS_LABEL"))
        assertTrue(figures.getValue("Plugins").contains("PLUGIN_COUNT"))
        assertEquals("10,000", GalleryPage.LIST.count)
        assertEquals(GalleryPage.PLUGIN_COUNT.toString(), GalleryPage.PLUGINS.count)
        for (p in GalleryPage.entries - listOf(GalleryPage.LIST, GalleryPage.PLUGINS)) assertNull(p.count)
    }

    @Test
    fun theSubtitleCountsThePagesAndThePlugins() {
        val names = Regex("""PLUGIN_NAMES: \[&str; (\d+)\]""").find(plugins)!!.groupValues[1].toInt()
        assertEquals(names, GalleryPage.PLUGIN_COUNT)
        assertTrue(home.contains("\"{} pages and {PLUGIN_COUNT} plugins\", Page::ALL.len()"))
        assertEquals("12 pages and 2 plugins", GalleryPage.subtitleLine())
    }

    @Test
    fun onlyTheListOpensAPageInTheTwin() {
        assertEquals(Screen.LIST, GalleryPage.LIST.opens)
        for (p in GalleryPage.entries - GalleryPage.LIST) assertNull(p.title, p.opens)
    }

    @Test
    fun theHomeTextsAreTheGalleries() {
        assertTrue(home.contains("top_bar(\"${HomeText.TITLE}\").large()"))
        assertTrue(home.contains("text(\"${HomeText.COUNTER_TITLE}\")"))
        assertTrue(home.contains("caption(\"${HomeText.COUNTER_CAPTION}\")"))
        assertTrue(home.contains("button(\"${HomeText.ADD_ONE}\")"))
        assertTrue(home.contains("button(\"${HomeText.RESET}\")"))
        assertTrue(home.contains("text(\"${HomeText.THEME_TITLE}\")"))
        assertTrue(home.contains(".label(\"${HomeText.THEME_LABEL}\")"))
        assertTrue(home.contains("switch_row(\"${HomeText.REDUCE_MOTION}\")"))
        assertTrue(home.contains(".subtitle(\"${HomeText.REDUCE_MOTION_HINT}\")"))
        assertTrue(home.contains("list_section(\"${HomeText.PAGES_TITLE}\""))
        assertTrue(home.contains(".count(Page::ALL.len().to_string())"))
        val modes = Regex("""\(ThemeMode::\w+, "(\w+)"\)""").findAll(home).map { it.groupValues[1] }.toList()
        assertEquals(modes, HomeText.THEME_NAMES)
    }

    @Test
    fun theHomeOrderIsTheSubtitleTheCountersCardTheThemeCardThenThePages() {
        val screen = home.substring(home.indexOf("pub(crate) fn screen("), home.indexOf("/// The Counter card"))
        val calls = mapOf(
            HomeSection.SUBTITLE to "caption(subtitle_line())",
            HomeSection.COUNTER to "counter_card(g)",
            HomeSection.THEME to "theme_card(g)",
            HomeSection.PAGES to "pages_section(g)",
            HomeSection.ROOM to "room_below()",
        )
        assertEquals(calls.keys.toList(), HomeSection.entries)
        val places = HomeSection.entries.map { screen.indexOf(calls.getValue(it)) }
        assertTrue(places.toString(), places.all { it >= 0 } && places == places.sorted())
    }

    @Test
    fun thePagesPageIsALargeTitleOverTheTwelveRows() {
        assertTrue(pages.contains("top_bar(\"${HomeText.PAGES_PAGE_TITLE}\").large()"))
        assertTrue(pages.contains("pages_section(g)"))
        assertTrue(home.contains("list_section(\"Pages\", rows).count("))
    }
}
