package dev.framebind.composetwin

/**
 * The numbers of the glass page: the List page of the gallery's Glass look, whose rows scroll under a
 * floating capsule tab bar (crates/framebind-look-glass/src/tokens.rs and model/mod.rs,
 * crates/framebind-widgets/src/tab_bar.rs, crates/framebind-gallery/src/list_glass.rs). All in dp.
 * GlassModelTest compares each with its source. Plain Kotlin, so the JVM tests can read it.
 */
object GlassTokens {
    const val BAR_HEIGHT = 62f
    const val BAR_SIDE = 21f

    /** The room under the bar; the system bar's inset when that is more. */
    const val BAR_BOTTOM = 26f

    /** The bar's width: this much for each tab, at most [BAR_MAX_WIDTH], within the window's sides. */
    const val TAB_WIDTH = 90f
    const val BAR_MAX_WIDTH = 480f
    const val PILL_HEIGHT = 54f
    const val ICON = 22f
    const val LABEL_SIZE = 10f

    /** The sigma of the Gaussian over what lies under the bar. */
    const val BLUR_SIGMA = 16f

    const val ROW_HEIGHT = 62f
    const val ROW_PADDING = 16f
    const val AVATAR_SIZE = 40f
    const val GROUP_RADIUS = 26f
    const val HEADER_INSET = 4f
    const val HEADER_GAP = 8f
}

object GlassModel {
    /**
     * The radius that makes `RenderEffect.createBlurEffect` blur with a Gaussian of [sigmaPx]: Android
     * takes a radius and gives Skia the sigma `0.57735 * radius + 0.5` (`Blur::convertRadiusToSigma`
     * in its HWUI library).
     */
    fun blurRadius(sigmaPx: Float): Float = ((sigmaPx - 0.5f) / 0.57735f).coerceAtLeast(0f)

    /** How wide the bar may be with [tabs] tabs at [fontScale], in dp; the window's sides limit it further. */
    fun barWidth(tabs: Int, fontScale: Float): Float =
        (GlassTokens.TAB_WIDTH * tabs * fontScale.coerceAtLeast(1f)).coerceAtMost(GlassTokens.BAR_MAX_WIDTH)
}

/**
 * The list's entries: [ids], ascending, in groups by the time they fall in, each under a header, as the
 * gallery's `ListModel::grouped_at`. An entry is one number, so 10,000 rows take one array: a row's own
 * number, or a header's, which is below 0.
 */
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

    /** A key no other entry has, the same after a delete above it: the entry itself. */
    fun key(index: Int): Int = entries[index]

    /** The header at [index], or null for a row. */
    fun header(index: Int): TimeSection? =
        entries[index].let { if (it < 0) TimeSection.entries[-1 - it] else null }

    /** The row's number at [index], which holds no header. */
    fun row(index: Int): Int = entries[index]

    /** Whether the row at [index] is the first of its group, and whether it is the last. */
    fun isFirst(index: Int): Boolean = entries[index - 1] < 0
    fun isLast(index: Int): Boolean = index == entries.lastIndex || entries[index + 1] < 0
}
