package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Test

/** The sheets page's fixture, as crates/framebind-gallery/src/scene_set/sheets.rs. */
class SheetsModelTest {
    @Test
    fun theSheetCoversTheLowerSixtyPercent() {
        assertEquals(0.6f, SheetsModel.SHEET_FRACTION, 0f)
    }

    @Test
    fun theSheetsTextIsTheGalleries() {
        assertEquals("Sheet", SheetsModel.SHEET_TITLE)
        assertEquals("An opaque sheet over the lower part of the page.", SheetsModel.SHEET_BODY)
        assertEquals("Done", SheetsModel.SHEET_BUTTON)
    }

    @Test
    fun theDialogsTextIsTheGalleries() {
        assertEquals("Fixture dialog", SheetsModel.DIALOG_TITLE)
        assertEquals("A dialog over the sheet and the cards.", SheetsModel.DIALOG_BODY)
        assertEquals("Close", SheetsModel.DIALOG_BUTTON)
    }

    @Test
    fun theDialogsCardIsAtMost560DpWide() {
        assertEquals(560f, SheetsModel.DIALOG_MAX_WIDTH_DP, 0f)
    }
}
