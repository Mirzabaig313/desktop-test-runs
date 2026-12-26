package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Controls page's cards and texts against the gallery's Controls section
 * (`control_states/`): the same cards in the same order, with the same headers and texts.
 */
class ControlsFixturesTest {
    private fun gallery(file: String) =
        FrameworkSource.read("crates/framebind-gallery/src/control_states/$file")

    @Test
    fun theCardsAreTheGallerysInTheGallerysOrder() {
        val section = gallery("mod.rs")
        val body = section.substring(section.indexOf("column(("), section.indexOf("))\n    .gap"))
        // `tokens::tokens_card(),` and `top_bar::top_bar_card(),` name the module first.
        val order = Regex("""(\w+)::\w+\(\)""").findAll(body).map { it.groupValues[1] }.toList()
        val twin = ControlsFixtures.CARDS.map { it.file.substringBefore('/').removeSuffix(".rs") }
        assertEquals(order, twin)
    }

    @Test
    fun eachCardHasTheGallerysHeader() {
        for (card in ControlsFixtures.CARDS) {
            val header = """card_header("${card.title}", "${card.status}")"""
            assertTrue("${card.file}: $header", gallery(card.file).contains(header))
        }
    }

    @Test
    fun eachTextIsOneTheGalleryCardShows() {
        for (card in ControlsFixtures.CARDS) {
            val source = gallery(card.file)
            for (text in card.texts) {
                assertTrue("${card.file}: \"$text\"", source.contains("\"$text\""))
            }
        }
    }

    @Test
    fun theFilterChipsAreTheGallerys() {
        val source = gallery("chip/mod.rs")
        val filters = Regex("""const FILTERS: \[&str; \d\] = \[([^\]]*)]""").find(source)
            ?: error("no FILTERS")
        val names = Regex(""""([^"]*)"""").findAll(filters.groupValues[1]).map { it.groupValues[1] }
        assertEquals(names.toList(), ControlsFixtures.FILTERS)
    }

    @Test
    fun theSwitchStatesAreTheGallerys() {
        val source = gallery("switch/mod.rs")
        for ((label, on, enabled) in ControlsFixtures.SWITCH_STATES) {
            assertTrue(label, source.contains("""state("$label", $on, $enabled)"""))
        }
        assertEquals(4, ControlsFixtures.SWITCH_STATES.size)
    }

    @Test
    fun theCheckboxStatesAreTheGallerys() {
        val states = Regex("""state\("([^"]*)", (true|false), (true|false), (true|false)\)""")
            .findAll(gallery("checkbox/mod.rs"))
            .map { found ->
                val (label, on, mixed, enabled) = found.destructured
                val state = when {
                    mixed.toBoolean() -> CheckState.MIXED
                    on.toBoolean() -> CheckState.ON
                    else -> CheckState.OFF
                }
                Triple(label, state, enabled.toBoolean())
            }.toList()
        assertEquals(5, states.size)
        assertEquals(states, ControlsFixtures.CHECKBOX_STATES)
    }

    @Test
    fun theRemindersAreTheGallerys() {
        val items = Regex("""item\("([^"]*)", items\[\d]\)""")
            .findAll(gallery("checkbox/mod.rs")).map { it.groupValues[1] }.toList()
        assertEquals(items, ControlsFixtures.REMINDERS)
        assertEquals(items.size, Reminders().items.size)
    }

    @Test
    fun theRadioGroupsAreTheGallerys() {
        val field = { block: String, name: String ->
            Regex("""\b$name: (.*),\n""").find(block)?.groupValues?.get(1) ?: error("no $name")
        }
        val index = { value: String -> Regex("""Some\((\d+)\)""").find(value)?.groupValues?.get(1)?.toInt() }
        val groups = gallery("radio/mod.rs").split("group(Group {\n").drop(1).map { rest ->
            val block = rest.substringBefore("})")
            ControlsFixtures.RadioCase(
                name = field(block, "name").trim('"'),
                note = field(block, "note").trim('"'),
                labels = Regex(""""([^"]*)"""").findAll(field(block, "labels"))
                    .map { it.groupValues[1] }.toList(),
                first = index(field(block, "first")),
                disabled = index(field(block, "disabled")),
                enabled = field(block, "enabled").toBoolean(),
            )
        }
        assertEquals(4, groups.size)
        assertEquals(groups, ControlsFixtures.RADIO_GROUPS)
    }

    @Test
    fun theSlidersStartWhereTheGallerysDo() {
        val source = gallery("slider/mod.rs")
        assertTrue(source.contains("let volume = signal(${ControlsFixtures.VOLUME}_f32);"))
        val rating = """kept("Rating", signal(${ControlsFixtures.RATING}), true)"""
        val range = ".range(0.0, ${ControlsFixtures.RATING_MAX}).step(${ControlsFixtures.RATING_STEP})"
        assertTrue(source.contains(rating + range))
        val brightness = """kept("Brightness", signal(${ControlsFixtures.BRIGHTNESS}), false)"""
        assertTrue(source.contains(brightness))
    }

    @Test
    fun theTabBarCardHasTheGallerysTabsAndIcons() {
        val source = gallery("tab_bar/mod.rs")
        val tabs = Regex("""\.tab\("([^"]*)", \|t\| t\.icon\(icons::(\w+)\)\)""")
            .findAll(source).map { it.groupValues[1] to it.groupValues[2] }.toList()
        val twin = ControlsFixtures.TAB_BAR_TABS.map { it.first to it.second.name }
        assertEquals(tabs.map { it.first to it.second.lowercase().replace('_', '-') }, twin)
        // Each tab's icon is a path set the twin carries and the gallery checks.
        for ((_, icon) in ControlsFixtures.TAB_BAR_TABS) assertTrue(icon.name, icon in Lucide.ALL)
    }

    @Test
    fun theBarButtonsCountInTheGallerysLine() {
        val source = gallery("top_bar/mod.rs")
        assertTrue(source.contains("""format!("Bar buttons tapped: {}", taps.get())"""))
        assertEquals("Bar buttons tapped: 0", TopBarTaps().text())
        assertEquals("Bar buttons tapped: 2", TopBarTaps().tapped().tapped().text())
    }

    @Test
    fun theOpenTabTextCountsFromOneAsTheGalleryDoes() {
        val source = gallery("tab_bar/mod.rs")
        assertTrue(source.contains("""format!("Open tab: {}", selected.get() + 1)"""))
        assertEquals("Open tab: 1", TabBarState().openText())
    }
}
