package dev.framebind.nativetwin

import android.content.Context
import android.view.View
import android.view.ViewGroup

/**
 * A wrapping row (the platform has none), as the gallery's `row(...).wrap().gap(..)`: children
 * left to right with [gapPx] between them, wrapping onto the next line when the next child does
 * not fit, with [gapPx] between lines too; each line as tall as its tallest child, children
 * centred in their line. Measures and lays out without allocating.
 */
class FlowLayout(context: Context, private val gapPx: Int) : ViewGroup(context) {
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val maxWidth = MeasureSpec.getSize(widthMeasureSpec) - paddingLeft - paddingRight
        val childWidthSpec = MeasureSpec.makeMeasureSpec(maxOf(maxWidth, 0), MeasureSpec.AT_MOST)
        val childHeightSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        var x = 0
        var lineHeight = 0
        var height = 0
        var widest = 0
        var first = true
        for (i in 0 until childCount) {
            val c = getChildAt(i)
            if (c.visibility == View.GONE) continue
            c.measure(childWidthSpec, childHeightSpec)
            val w = c.measuredWidth
            if (!first && x + gapPx + w > maxWidth) {
                height += lineHeight + gapPx
                x = 0
                lineHeight = 0
                first = true
            }
            x += if (first) w else gapPx + w
            first = false
            lineHeight = maxOf(lineHeight, c.measuredHeight)
            widest = maxOf(widest, x)
        }
        height += lineHeight
        setMeasuredDimension(
            resolveSize(widest + paddingLeft + paddingRight, widthMeasureSpec),
            resolveSize(height + paddingTop + paddingBottom, heightMeasureSpec),
        )
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val maxWidth = r - l - paddingLeft - paddingRight
        var lineStart = 0
        var y = paddingTop
        while (lineStart < childCount) {
            // One line: find its end and height, then place it.
            var end = lineStart
            var x = 0
            var lineHeight = 0
            var first = true
            while (end < childCount) {
                val c = getChildAt(end)
                if (c.visibility != View.GONE) {
                    val w = c.measuredWidth
                    if (!first && x + gapPx + w > maxWidth) break
                    x += if (first) w else gapPx + w
                    first = false
                    lineHeight = maxOf(lineHeight, c.measuredHeight)
                }
                end++
            }
            var cx = paddingLeft
            for (i in lineStart until end) {
                val c = getChildAt(i)
                if (c.visibility == View.GONE) continue
                val top = y + (lineHeight - c.measuredHeight) / 2
                c.layout(cx, top, cx + c.measuredWidth, top + c.measuredHeight)
                cx += c.measuredWidth + gapPx
            }
            y += lineHeight + gapPx
            lineStart = end
        }
    }
}
