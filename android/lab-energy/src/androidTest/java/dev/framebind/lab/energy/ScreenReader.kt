package dev.framebind.lab.energy

import android.graphics.Rect
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Reads the accessibility trees of the windows on the screen, to find the List row, a sheet's
 * "Done", a dialog's "Close", and the first visible list row or card. [roots] gives the root of
 * each window (a Compose dialog is a window of its own). It needs the connection with
 * accessibility on ([AutomationSwitch]).
 */
internal class ScreenReader(private val roots: () -> List<AccessibilityNodeInfo>) {

    /** What was found: the node's bounds on the screen and its label. */
    class Found(val bounds: Rect, val label: String)

    /** The first node named [label] (see [isNamed]), or null. */
    fun findNamed(label: String): Found? {
        var found: Found? = null
        walk { node ->
            if (found == null && labels(node).any { isNamed(it, label) }) {
                found = Found(boundsOf(node), label)
            }
        }
        return found
    }

    /**
     * The visible node named [label] (see [isNamed]) with the smallest top: the first card's
     * "Open" when every card has one.
     */
    fun findTopmost(label: String): Found? {
        var best: Found? = null
        walk { node ->
            if (node.isVisibleToUser && labels(node).any { isNamed(it, label) }) {
                val bounds = boundsOf(node)
                if (best == null || bounds.top < best!!.bounds.top) best = Found(bounds, label)
            }
        }
        return best
    }

    /**
     * The label of the topmost visible node whose text or content description starts with
     * `<prefix> <number>` (`Row` for a list row of the gallery or of a twin, `Card` for a card of
     * the gallery's feed), and that number. Null when the tree holds none.
     */
    fun firstVisible(prefix: String): Pair<String, Int>? {
        var bestTop = Int.MAX_VALUE
        var best: Pair<String, Int>? = null
        val pattern = Regex("^${Regex.escape(prefix)} (\\d+)")
        walk { node ->
            val match = numberedLabel(node, pattern)
            if (match != null && node.isVisibleToUser) {
                val top = boundsOf(node).top
                if (best == null || top < bestTop) {
                    bestTop = top
                    best = match
                }
            }
        }
        return best
    }

    private fun numberedLabel(node: AccessibilityNodeInfo, pattern: Regex): Pair<String, Int>? {
        for (label in labels(node)) {
            val number = pattern.find(label)?.groupValues?.get(1)?.toIntOrNull()
            if (number != null) return label to number
        }
        return null
    }

    /**
     * Whether [text] names [label]: it is [label], or it starts with [label] and ", ". A row of
     * the redesigned gallery is named by its title, subtitle and value joined ("Row 3, Item 3 of
     * 10,000, 09:27"), as a native list item is; "Row 3" never names "Row 30, ...".
     */
    private fun isNamed(text: String, label: String): Boolean =
        text == label || text.startsWith("$label, ")

    private fun labels(node: AccessibilityNodeInfo): List<String> =
        listOfNotNull(node.text?.toString(), node.contentDescription?.toString())

    private fun boundsOf(node: AccessibilityNodeInfo): Rect =
        Rect().also { node.getBoundsInScreen(it) }

    /** Depth-first walk over at most [MAX_NODES] nodes of all the windows. */
    private fun walk(visit: (AccessibilityNodeInfo) -> Unit) {
        val pending = ArrayDeque<AccessibilityNodeInfo>()
        roots().forEach(pending::addLast)
        var seen = 0
        while (pending.isNotEmpty() && seen < MAX_NODES) {
            val node = pending.removeLast()
            seen++
            visit(node)
            for (index in 0 until node.childCount) node.getChild(index)?.let(pending::addLast)
        }
    }

    private companion object {
        /** A bound on the walk: a window with more nodes than this is cut. */
        const val MAX_NODES = 5_000
    }
}
