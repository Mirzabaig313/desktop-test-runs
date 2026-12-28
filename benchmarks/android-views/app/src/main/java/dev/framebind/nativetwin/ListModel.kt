package dev.framebind.nativetwin

class Item(val id: Int, val title: String, val subtitle: String)

object ListModel {
    const val ITEMS = 10_000

    const val NONE = 0

    const val ROW_HEIGHT_DP = 72f

    fun items(): ArrayList<Item> {
        val list = ArrayList<Item>(ITEMS)
        for (id in 1..ITEMS) {
            list.add(Item(id, "Row $id", "Item $id of $ITEMS · tap, or swipe right to delete"))
        }
        return list
    }

    fun headerLine(count: Int, tapped: Int): String =
        if (tapped == NONE) {
            "$count rows · tap a row, swipe one right to delete"
        } else {
            "$count rows · tapped Row $tapped"
        }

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
