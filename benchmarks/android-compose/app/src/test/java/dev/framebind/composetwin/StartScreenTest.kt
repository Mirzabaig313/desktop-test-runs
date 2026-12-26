package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The `open` extra: only the exact values `feed`, `sheets`, `sheets-island`, `transition`,
 * `live-update`, `controls`, `https`, `platform`, `images`, `mixed`, `refresh`, `grid`,
 * `sections` and `glass`.
 */
class StartScreenTest {
    @Test
    fun openFeedShowsTheFeed() {
        assertEquals(Screen.FEED, StartScreen.fromExtra("feed"))
    }

    @Test
    fun openSheetsShowsTheSheets() {
        assertEquals(Screen.SHEETS, StartScreen.fromExtra("sheets"))
    }

    @Test
    fun openSheetsIslandShowsIslandSheets() {
        assertEquals(Screen.SHEETS_ISLAND, StartScreen.fromExtra("sheets-island"))
    }

    @Test
    fun openTransitionShowsTheTransitionRoot() {
        assertEquals(Screen.TRANSITION, StartScreen.fromExtra("transition"))
    }

    @Test
    fun openLiveUpdateShowsTheLiveUpdatePage() {
        assertEquals(Screen.LIVE_UPDATE, StartScreen.fromExtra("live-update"))
    }

    @Test
    fun openControlsShowsTheControlsPage() {
        assertEquals(Screen.CONTROLS, StartScreen.fromExtra("controls"))
    }

    @Test
    fun openHttpsShowsTheHttpsPage() {
        assertEquals(Screen.HTTPS, StartScreen.fromExtra("https"))
    }

    @Test
    fun platformOpensThePlatformScreen() {
        assertEquals(Screen.PLATFORM, StartScreen.fromExtra("platform"))
    }

    @Test
    fun imagesOpensTheImagesScreen() {
        assertEquals(Screen.IMAGES, StartScreen.fromExtra("images"))
    }

    @Test
    fun mixedAndSectionsOpenTheirScreens() {
        assertEquals(Screen.MIXED, StartScreen.fromExtra("mixed"))
        assertEquals(Screen.SECTIONS, StartScreen.fromExtra("sections"))
    }

    @Test
    fun refreshAndGridOpenTheirScreens() {
        assertEquals(Screen.REFRESH, StartScreen.fromExtra("refresh"))
        assertEquals(Screen.GRID, StartScreen.fromExtra("grid"))
    }

    @Test
    fun glassOpensTheGlassPage() {
        assertEquals(Screen.GLASS, StartScreen.fromExtra("glass"))
    }

    @Test
    fun noExtraShowsHome() {
        assertEquals(Screen.HOME, StartScreen.fromExtra(null))
    }

    @Test
    fun otherValuesAreIgnored() {
        assertEquals(Screen.HOME, StartScreen.fromExtra("list"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("s2"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Feed"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Sheets"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("text"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("s3"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("s9"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Sheets-Island"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("sheets_island"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Live-Update"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("live_update"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("liveupdate"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Controls"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("control"))
        assertEquals(Screen.HOME, StartScreen.fromExtra(" controls"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("controls "))
        assertEquals(Screen.HOME, StartScreen.fromExtra(" feed"))
        assertEquals(Screen.HOME, StartScreen.fromExtra(""))
        assertEquals(Screen.HOME, StartScreen.fromExtra("HTTPS"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("http"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Platform"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("platforms"))
        assertEquals(Screen.HOME, StartScreen.fromExtra(" platform"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Images"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("image"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("images "))
        assertEquals(Screen.HOME, StartScreen.fromExtra("lists"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Mixed"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("mixed heights"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Refresh"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Grid"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("section"))
        assertEquals(Screen.HOME, StartScreen.fromExtra("Glass"))
    }

    @Test
    fun theExtraIsNamedOpen() {
        assertEquals("open", StartScreen.EXTRA_OPEN)
    }
}
