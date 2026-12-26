package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class ListModelTest {
    @Test
    fun items_are_built_once_with_the_gallery_strings() {
        val items = ListModel.items()
        assertEquals(10_000, items.size)
        assertEquals(1, items[0].id)
        assertEquals("Row 1", items[0].title)
        assertEquals("Item 1 of 10000 · tap, or swipe right to delete", items[0].subtitle)
        assertEquals(10_000, items[9_999].id)
        assertEquals("Row 10000", items[9_999].title)
        assertEquals("Item 10000 of 10000 · tap, or swipe right to delete", items[9_999].subtitle)
        // The strings are stored, not built by the getters: the row reached by index and the
        // row reached by id hand out the identical instance (a computed `get() = "Row $id"`
        // would give two). So a bind reads prebuilt strings.
        val byIndex = items[41]
        val byId = items.first { it.id == 42 }
        assertSame(byIndex.title, byId.title)
        assertSame(byIndex.subtitle, byId.subtitle)
        // Rebuilding gives the same text.
        assertEquals(items.map { it.title }, ListModel.items().map { it.title })
    }

    @Test
    fun header_line_matches_list_rs() {
        assertEquals(
            "10000 rows · tap a row, swipe one right to delete",
            ListModel.headerLine(10_000, ListModel.NONE),
        )
        assertEquals("9999 rows · tapped Row 3", ListModel.headerLine(9_999, 3))
    }

    @Test
    fun remove_by_id_keeps_the_order() {
        val items = ListModel.items()
        assertEquals(true, ListModel.remove(items, 2))
        assertEquals(9_999, items.size)
        assertEquals(listOf(1, 3, 4), items.take(3).map { it.id })
        assertEquals(false, ListModel.remove(items, 2))
    }
}
