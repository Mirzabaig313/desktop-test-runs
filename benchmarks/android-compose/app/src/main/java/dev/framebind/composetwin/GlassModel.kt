package dev.framebind.composetwin

object GlassTokens {
    const val BAR_HEIGHT = 62f
    const val BAR_SIDE = 21f

    const val BAR_BOTTOM = 26f

    const val TAB_WIDTH = 90f
    const val BAR_MAX_WIDTH = 480f
    const val PILL_HEIGHT = 54f
    const val ICON = 22f
    const val LABEL_SIZE = 10f

    const val BLUR_SIGMA = 16f

    const val ROW_HEIGHT = 62f
    const val ROW_PADDING = 16f
    const val AVATAR_SIZE = 40f
    const val GROUP_RADIUS = 26f
    const val HEADER_INSET = 4f
    const val HEADER_GAP = 8f
}

object GlassModel {
    fun blurRadius(sigmaPx: Float): Float = ((sigmaPx - 0.5f) / 0.57735f).coerceAtLeast(0f)

    fun barWidth(tabs: Int, fontScale: Float): Float =
        (GlassTokens.TAB_WIDTH * tabs * fontScale.coerceAtLeast(1f)).coerceAtMost(GlassTokens.BAR_MAX_WIDTH)
}

class GlassEntries(ids: IntArray) {
    private val entries: IntArray

    init {
        val all = IntArray(ids.size + TimeSection.entries.size)
        var count = 0
        var last: TimeSection? = null
        for (id in ids) {
            val section = ListData.timeSection(id)
            if (section != last) all[count++] = -1 - section.ordinal
            last = section
            all[count++] = id
        }
        entries = all.copyOf(count)
    }

    val size: Int get() = entries.size

    fun key(index: Int): Int = entries[index]

    fun header(index: Int): TimeSection? =
        entries[index].let { if (it < 0) TimeSection.entries[-1 - it] else null }

    fun row(index: Int): Int = entries[index]

    fun isFirst(index: Int): Boolean = entries[index - 1] < 0
    fun isLast(index: Int): Boolean = index == entries.lastIndex || entries[index + 1] < 0
}
