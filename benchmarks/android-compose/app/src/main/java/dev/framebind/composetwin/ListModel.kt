package dev.framebind.composetwin

data class ListModel(
    val filter: ListFilter = ListFilter.ALL,
    val query: String = "",
    val deleted: List<Int> = emptyList(),
    val selected: List<Int> = emptyList(),
) {
    val selecting: Boolean get() = selected.isNotEmpty()

    fun withFilter(next: ListFilter): ListModel = if (next == filter) this else copy(filter = next)

    fun withQuery(text: String): ListModel {
        val wanted = text.trim().lowercase()
        return if (wanted == query) this else copy(query = wanted)
    }

    fun visible(): IntArray = ListData.matchingIds(filter, query, deleted)

    fun isDeleted(id: Int): Boolean = deleted.binarySearch(id) >= 0

    fun isSelected(id: Int): Boolean = id in selected

    fun delete(id: Int): ListModel {
        if (id !in 1..ListData.ITEMS) return this
        val at = deleted.binarySearch(id)
        if (at >= 0) return this
        val next = deleted.toMutableList().apply { add(-at - 1, id) }
        return copy(deleted = next, selected = selected - id)
    }

    fun restore(id: Int): ListModel {
        val at = deleted.binarySearch(id)
        if (at < 0) return this
        return copy(deleted = deleted.toMutableList().apply { removeAt(at) })
    }

    fun select(id: Int): ListModel {
        if (id !in 1..ListData.ITEMS || isDeleted(id) || isSelected(id)) return this
        return copy(selected = selected + id)
    }

    fun toggle(id: Int): ListModel =
        if (isSelected(id)) copy(selected = selected - id) else select(id)

    fun clearSelection(): ListModel = if (selecting) copy(selected = emptyList()) else this

    companion object {
        const val COMMIT_SHARE = 0.4f

        fun commitDistance(width: Float): Float = width * COMMIT_SHARE
    }
}

object ListText {
    const val TITLE = "List"
    const val SEARCH_LABEL = "Search rows"
    const val CHIPS_LABEL = "Filter"
    const val DELETE_LABEL = "Delete"
    const val UNDO = "Undo"

    fun deleted(id: Int): String = "Row $id deleted"
}
