package dev.framebind.lab.energy

import android.graphics.Rect
import android.view.accessibility.AccessibilityNodeInfo

/** Reads the accessibility trees of all windows. */
internal class ScreenReader(private val roots: () -> List<AccessibilityNodeInfo>) {

    class Found(val bounds: Rect, val label: String)

    fun findNamed(label: String): Found? {
        var found: Found? = null
        walk { node ->
            if (found == null && labels(node).any { isNamed(it, label) }) {
                found = Found(boundsOf(node), label)
            }
        }
        return found
    }

    /** The one with the smallest top. */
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

    /** The topmost node labelled `<prefix> <number>`, and the number. */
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
     * A label matches alone or followed by ", ": rows join title, subtitle and value. "Row 3" does
     * not match "Row 30".
     */
    private fun isNamed(text: String, label: String): Boolean =
        text == label || text.startsWith("$label, ")

    private fun labels(node: AccessibilityNodeInfo): List<String> =
        listOfNotNull(node.text?.toString(), node.contentDescription?.toString())

    private fun boundsOf(node: AccessibilityNodeInfo): Rect =
        Rect().also { node.getBoundsInScreen(it) }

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
        const val MAX_NODES = 5_000
    }
}
