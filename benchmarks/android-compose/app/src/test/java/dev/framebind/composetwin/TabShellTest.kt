package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The tab shell's back stacks as plain Kotlin, as the gallery's shell (`tab_form.rs`) behaves:
 * one stack for each tab, a page opened from a row is pushed on the shown tab with the bar
 * visible, a tab switch drops the pushed page, a tap on the chosen tab pops to its root, Back pops
 * or shows Home or leaves, and the bar is hidden while the keyboard is up.
 */
class TabShellTest {
    private val tabForm by lazy { FrameworkSource.read("crates/framebind-gallery/src/tab_form.rs") }

    private val start = NavState()
    private val listOnHome = start.open(GalleryPage.LIST)
    private val listOnPages = start.selectTab(Tab.PAGES).open(GalleryPage.LIST)

    @Test
    fun theTwinStartsOnTheHomeTabAtItsRoot() {
        assertEquals(Screen.HOME, start.screen)
        assertEquals(Tab.HOME, start.tab)
    }

    @Test
    fun aRowPushesItsPageOnTheShownTabAndTheBarStays() {
        assertEquals(NavState(Screen.LIST, Tab.HOME), listOnHome)
        assertEquals(NavState(Screen.LIST, Tab.PAGES), listOnPages)
        assertTrue(listOnHome.showsBar(imeUp = false))
        assertTrue(listOnPages.showsBar(imeUp = false))
    }

    @Test
    fun aPageThePhoneTwinHasNotBuiltDoesNotOpen() {
        for (page in GalleryPage.entries - GalleryPage.LIST) assertSame(start, start.open(page))
    }

    @Test
    fun aPageAlreadyPushedIsNotPushedAgain() {
        assertSame(listOnHome, listOnHome.open(GalleryPage.LIST))
    }

    @Test
    fun aTabSwitchDropsThePushedPageAndShowsTheOtherTabsRoot() {
        assertEquals(NavState(Screen.HOME, Tab.FIELDS), listOnHome.selectTab(Tab.FIELDS))
        assertEquals(NavState(Screen.HOME, Tab.HOME), listOnPages.selectTab(Tab.HOME))
    }

    @Test
    fun aTapOnTheChosenTabPopsToItsRoot() {
        assertEquals(start, listOnHome.selectTab(Tab.HOME))
        assertEquals(NavState(Screen.HOME, Tab.PAGES), listOnPages.selectTab(Tab.PAGES))
    }

    @Test
    fun aTapOnTheChosenTabAtItsRootChangesNothing() {
        assertSame(start, start.selectTab(Tab.HOME))
        val pages = start.selectTab(Tab.PAGES)
        assertSame(pages, pages.selectTab(Tab.PAGES))
    }

    @Test
    fun backPopsAPushedPageAndStaysOnItsTab() {
        assertEquals(start, listOnHome.back())
        assertEquals(NavState(Screen.HOME, Tab.PAGES), listOnPages.back())
    }

    @Test
    fun backAtAnotherTabsRootShowsHome() {
        for (tab in listOf(Tab.PAGES, Tab.FIELDS, Tab.LAB)) {
            assertEquals(start, NavState(Screen.HOME, tab).back())
        }
    }

    @Test
    fun backAtHomesRootLeavesTheApp() {
        assertNull(start.back())
    }

    @Test
    fun theStartOnlyPagesKeepTheirOwnBack() {
        for (page in listOf(Screen.FEED, Screen.SHEETS, Screen.SHEETS_ISLAND, Screen.TRANSITION, Screen.CONTROLS)) {
            assertNull(page.name, NavState(page).back())
        }
        assertEquals(NavState(Screen.TRANSITION), NavState(Screen.TEXT).back())
    }

    @Test
    fun theBarShowsOnTheShellOnlyAndNotWhileTheKeyboardIsUp() {
        assertTrue(start.showsBar(imeUp = false))
        assertFalse(start.showsBar(imeUp = true))
        assertFalse(listOnHome.showsBar(imeUp = true))
        for (page in listOf(Screen.FEED, Screen.SHEETS, Screen.SHEETS_ISLAND, Screen.TRANSITION, Screen.TEXT,
            Screen.LIVE_UPDATE, Screen.CLIPBOARD, Screen.OVERLAY, Screen.CONTROLS)) {
            assertFalse(page.name, NavState(page).showsBar(imeUp = false))
        }
    }

    @Test
    fun aMoveIsAPushAPopOrATabSwitchWhichSlidesNothing() {
        assertEquals(Move.PUSH, start.moveTo(listOnHome))
        assertEquals(Move.POP, listOnHome.moveTo(start))
        assertEquals(Move.TAB, start.moveTo(NavState(Screen.HOME, Tab.PAGES)))
        assertEquals(Move.TAB, listOnHome.moveTo(NavState(Screen.HOME, Tab.LAB)))
        assertEquals(Move.PUSH, NavState(Screen.TRANSITION).moveTo(NavState(Screen.TEXT)))
        assertEquals(Move.POP, NavState(Screen.TEXT).moveTo(NavState(Screen.TRANSITION)))
        assertEquals(Move.NONE, start.moveTo(start))
    }

    @Test
    fun aMoveSlidesOnlyWithinOneTab() {
        assertFalse(Move.TAB.slides)
        assertFalse(Move.NONE.slides)
        assertTrue(Move.PUSH.slides)
        assertTrue(Move.POP.slides)
    }

    @Test
    fun aPagePoppedByATabSwitchHasItsStateDropped() {
        // The saved state of a popped page goes whatever way it was popped.
        assertEquals(Screen.LIST, PageStates.droppedOnMove(listOnHome.screen, listOnHome.selectTab(Tab.LAB).screen))
        assertEquals(Screen.LIST, PageStates.droppedOnMove(listOnPages.screen, listOnPages.selectTab(Tab.PAGES).screen))
    }

    @Test
    fun eachTabRootKeepsItsOwnSavedStateAndAPushedPageItsOwn() {
        val keys = Tab.entries.map { NavState(Screen.HOME, it).key } + listOnHome.key
        assertEquals(keys.size, keys.toSet().size)
        assertEquals(listOnHome.key, listOnPages.key)
        assertNotEquals(start.key, listOnHome.key)
    }

    @Test
    fun theTabsAreTheGalleriesInOrderWithItsLabelsAndIcons() {
        val all = tabForm.substring(tabForm.indexOf("pub(crate) const ALL: [Tab; 4]"))
        val order = Regex("""Tab::(\w+)""").findAll(all.substring(0, all.indexOf("];"))).map { it.groupValues[1].uppercase() }.toList()
        assertEquals(Tab.entries.map { it.name }, order)
        for (tab in Tab.entries) {
            val rust = tab.name.lowercase().replaceFirstChar { it.uppercase() }
            assertTrue(tab.label, tabForm.contains("Tab::$rust => \"${tab.label}\""))
            val icon = tab.icon.name.uppercase().replace('-', '_')
            assertTrue(tab.label, tabForm.contains("Tab::$rust => icons::$icon"))
        }
        assertEquals(ControlsFixtures.TAB_BAR_TABS.map { it.first to it.second.name }, Tab.entries.map { it.label to it.icon.name })
    }

    @Test
    fun theLabAndFieldsTabsShowAPlaceholderWithTheirTitleOnly() {
        assertEquals("Fields", Tab.FIELDS.placeholderTitle)
        assertEquals("Lab", Tab.LAB.placeholderTitle)
        assertNull(Tab.HOME.placeholderTitle)
        assertNull(Tab.PAGES.placeholderTitle)
    }
}
