package dev.framebind.nativetwin

/** One row's data, as the gallery's `Item` (list.rs): both strings built once, never per bind. */
class Item(val id: Int, val title: String, val subtitle: String)

/**
 * The List page's data and its header line (crates/framebind-gallery/src/list.rs). Plain
 * Kotlin.
 */
object ListModel {
    const val ITEMS = 10_000

    /** No row tapped yet. */
    const val NONE = 0

    /** Each row's height, in dp. */
    const val ROW_HEIGHT_DP = 72f

    /** The 10 000 items, built once when the page opens, as the gallery's `items()`. */
    fun items(): ArrayList<Item> {
        val list = ArrayList<Item>(ITEMS)
        for (id in 1..ITEMS) {
            list.add(Item(id, "Row $id", "Item $id of $ITEMS · tap, or swipe right to delete"))
        }
        return list
    }

    /** How many rows are left and which was tapped ([NONE] for none). Built on a change only. */
    fun headerLine(count: Int, tapped: Int): String =
        if (tapped == NONE) {
            "$count rows · tap a row, swipe one right to delete"
        } else {
            "$count rows · tapped Row $tapped"
        }

    /** Removes the item with [id], as the gallery's `retain`. Returns whether one was there. */
    fun remove(items: ArrayList<Item>, id: Int): Boolean {
        for (i in items.indices) {
            if (items[i].id == id) {
                items.removeAt(i)
                return true
            }
        }
        return false
    }
}
