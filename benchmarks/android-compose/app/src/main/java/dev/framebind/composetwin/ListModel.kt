package dev.framebind.composetwin

/**
 * What changes on the List page, as the gallery's `ListModel` (list_data.rs) holds it: the chosen
 * filter, the search text, the deleted rows and the selected rows. A value: each change returns a
 * new model, or this one when nothing changes, and the page keeps it in one state. The rows are
 * not stored, so a deleted row's place is its number and an undo puts it back where it was.
 * Plain Kotlin, so the JVM tests can read it.
 */
data class ListModel(
    val filter: ListFilter = ListFilter.ALL,
    /** The search text as the model keeps it: trimmed and lower case. */
    val query: String = "",
    /** The deleted rows' numbers, ascending. */
    val deleted: List<Int> = emptyList(),
    val selected: List<Int> = emptyList(),
) {
    val selecting: Boolean get() = selected.isNotEmpty()

    fun withFilter(next: ListFilter): ListModel = if (next == filter) this else copy(filter = next)

    /** Searches for [text], trimmed and in lower case. */
    fun withQuery(text: String): ListModel {
        val wanted = text.trim().lowercase()
        return if (wanted == query) this else copy(query = wanted)
    }

    /** The numbers of the rows the filter and the search leave, in order. */
    fun visible(): IntArray = ListData.matchingIds(filter, query, deleted)

    fun isDeleted(id: Int): Boolean = deleted.binarySearch(id) >= 0

    fun isSelected(id: Int): Boolean = id in selected

    /** Deletes row [id] and takes it out of the selection; no change for a deleted row or no row. */
    fun delete(id: Int): ListModel {
        if (id !in 1..ListData.ITEMS) return this
        val at = deleted.binarySearch(id)
        if (at >= 0) return this
        val next = deleted.toMutableList().apply { add(-at - 1, id) }
        return copy(deleted = next, selected = selected - id)
    }

    /** Puts a deleted row back: it returns to its place, since the order is the numbers'. */
    fun restore(id: Int): ListModel {
        val at = deleted.binarySearch(id)
        if (at < 0) return this
        return copy(deleted = deleted.toMutableList().apply { removeAt(at) })
    }

    /** Selects row [id] if it is a row that has not been deleted; it stays selected if it was. */
    fun select(id: Int): ListModel {
        if (id !in 1..ListData.ITEMS || isDeleted(id) || isSelected(id)) return this
        return copy(selected = selected + id)
    }

    /** Selects row [id], or takes it out of the selection when it is in it. */
    fun toggle(id: Int): ListModel =
        if (isSelected(id)) copy(selected = selected - id) else select(id)

    fun clearSelection(): ListModel = if (selecting) copy(selected = emptyList()) else this

    companion object {
        /** A release commits a delete past this share of the row's width (swipe/mod.rs). */
        const val COMMIT_SHARE = 0.4f

        /** The distance past which a release of a row [width] wide commits. */
        fun commitDistance(width: Float): Float = width * COMMIT_SHARE
    }
}

/** The texts of the List page that are not row fixtures (list.rs). */
object ListText {
    const val TITLE = "List"
    const val SEARCH_LABEL = "Search rows"
    const val CHIPS_LABEL = "Filter"
    const val DELETE_LABEL = "Delete"
    const val UNDO = "Undo"

    /** What the snackbar says after a swipe. */
    fun deleted(id: Int): String = "Row $id deleted"
}
