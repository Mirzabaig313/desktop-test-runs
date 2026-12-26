package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The List page's state, as the gallery's `ListModel` (`list_data.rs`) holds it: the chosen
 * filter, the search text, the deleted rows and the selected rows; a row's place is its number.
 * The old cases of this file (the header line, `items()` and `remove`) pinned a page the gallery
 * no longer has: the header line is gone and a row is not stored.
 */
class ListModelTest {
    private val list by lazy { FrameworkSource.read("crates/framebind-gallery/src/list.rs") }

    @Test
    fun aDeleteKeepsTheOrderAndAnUndoPutsOnlyItsRowBack() {
        val model = ListModel().delete(2).delete(5)
        assertEquals(listOf(1, 3, 4, 6), model.visible().take(4))
        val undone = model.restore(2)
        assertEquals(listOf(1, 2, 3, 4, 6), undone.visible().take(5))
        assertTrue(undone.isDeleted(5))
        assertEquals(9_999, undone.visible().size)
    }

    @Test
    fun aDeleteOfADeletedOrUnknownRowChangesNothing() {
        val model = ListModel().delete(2)
        assertSame(model, model.delete(2))
        assertSame(model, model.delete(0))
        assertSame(model, model.delete(10_001))
        assertSame(model, model.restore(7))
    }

    @Test
    fun aDeleteTakesTheRowOutOfTheSelection() {
        val model = ListModel().select(3).select(4).delete(3)
        assertFalse(model.isSelected(3))
        assertTrue(model.isSelected(4))
        assertEquals(1, model.selected.size)
    }

    @Test
    fun aDeletedRowCannotBeSelected() {
        assertFalse(ListModel().delete(3).select(3).selecting)
        assertFalse(ListModel().select(0).selecting)
        assertFalse(ListModel().select(10_001).selecting)
    }

    @Test
    fun aToggleSelectsAndDeselectsAndNoSelectionIsNotSelecting() {
        val model = ListModel().toggle(7)
        assertTrue(model.selecting)
        assertTrue(model.isSelected(7))
        assertFalse(model.toggle(7).selecting)
        assertEquals(1, model.select(7).selected.size)
    }

    @Test
    fun clearingTheSelectionKeepsTheDeletedRows() {
        val model = ListModel().delete(9).select(1).select(2).clearSelection()
        assertFalse(model.selecting)
        assertTrue(model.isDeleted(9))
        val none = ListModel()
        assertSame(none, none.clearSelection())
    }

    @Test
    fun theSearchTextIsTrimmedAndInLowerCase() {
        assertEquals("row 1", ListModel().withQuery("  Row 1 ").query)
        val model = ListModel().withQuery("ROW 1")
        assertSame(model, model.withQuery("row 1"))
        assertEquals(listOf(1, 10, 11, 12, 13), model.visible().take(5))
    }

    @Test
    fun theFilterAndTheSearchCombine() {
        val model = ListModel().withFilter(ListFilter.ARCHIVED).withQuery("5")
        assertTrue(model.visible().all { it % 5 == 0 && "row $it".contains("5") })
        assertTrue(model.visible().isNotEmpty())
        assertEquals(10_000, ListModel().withQuery("").withQuery("   ").visible().size)
        assertEquals(84, ListModel().withFilter(ListFilter.TODAY).visible().size)
    }

    @Test
    fun theSwipeCommitsPastFortyPercentAndTheRowIsSixtyEightDp() {
        assertEquals(0.4f, ListModel.COMMIT_SHARE, 0f)
        assertEquals(40f, ListModel.commitDistance(100f), 0f)
        val rustRow = FrameworkSource.f32(list, "ROW_HEIGHT")
        assertEquals(rustRow, ListGeometry.rowHeight(twoLines = true), 0f)
        assertEquals(68f, rustRow, 0f)
    }

    @Test
    fun theSearchPlaceholderAndTheSnackbarTextsAreTheGalleries() {
        assertTrue(list.contains("""const SEARCH_PLACEHOLDER: &str = "${ListData.SEARCH_PLACEHOLDER}";"""))
        assertTrue(list.contains(".label(\"${ListText.SEARCH_LABEL}\")"))
        assertTrue(list.contains("chip_row(chips).label(\"${ListText.CHIPS_LABEL}\")"))
        assertTrue(list.contains("page_bar(g, \"${ListText.TITLE}\", pushed)"))
        assertTrue(list.contains(".button_label(SwipeEdge::End, \"${ListText.DELETE_LABEL}\")"))
        assertTrue(list.contains(".button(\"${ListText.UNDO}\""))
        assertTrue(list.contains("format!(\"Row {id} deleted\")"))
        assertEquals("Row 7 deleted", ListText.deleted(7))
    }
}
