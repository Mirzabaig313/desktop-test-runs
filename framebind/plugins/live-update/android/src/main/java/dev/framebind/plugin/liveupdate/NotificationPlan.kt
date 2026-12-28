package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.Visibility

internal enum class Category { Progress, Stopwatch }

internal class PlanSegment(val length: Int, val argb: Int?)

internal class PlanPoint(val position: Int, val argb: Int?)

internal sealed interface PlanProgress {
    data object None : PlanProgress

    class Plain(val max: Int, val value: Int, val indeterminate: Boolean) : PlanProgress

    class Styled(
        val value: Int,
        val indeterminate: Boolean,
        val segments: List<PlanSegment>,
        val points: List<PlanPoint>,
    ) : PlanProgress
}

/**
 * One show as plain values, so that JVM tests can check the version branches, lock screen, timeout
 * and colors. [toString] prints no text.
 */
internal class NotificationPlan(
    val title: String,
    val text: String?,
    /** Null below API 36. */
    val chipText: String?,
    val progress: PlanProgress,
    val countdownMs: Long?,
    val visibility: Visibility,
    val publicTitle: String?,
    val category: Category,
    val timeoutMs: Long,
    val requestPromotion: Boolean,
) {
    override fun toString(): String =
        "NotificationPlan(titleBytes=${OutsideText.utf8Length(title)}, " +
            "text=${text != null}, chip=${chipText != null}, " +
            "progress=${progress.javaClass.simpleName}, countdown=${countdownMs != null}, " +
            "visibility=$visibility, publicTitle=${publicTitle != null}, category=$category, " +
            "timeoutMs=$timeoutMs, requestPromotion=$requestPromotion)"

    companion object {
        const val PROMOTION_API = 36

        fun of(
            content: LiveContent,
            platformLevel: Int,
            waitedMs: Long = 0,
        ): NotificationPlan {
            val promotes = platformLevel >= PROMOTION_API
            val lock = content.lockScreen
            return NotificationPlan(
                title = content.title,
                text = content.text,
                chipText = if (promotes) content.chipText else null,
                progress = progressOf(content.progress, promotes),
                countdownMs = content.countdownMs?.let { maxOf(it - waitedMs, 0) },
                visibility = when (lock) {
                    LockScreen.Hidden -> Visibility.Secret
                    is LockScreen.UnlessUserHides -> Visibility.Private
                    LockScreen.Shown -> Visibility.Public
                },
                publicTitle = (lock as? LockScreen.UnlessUserHides)?.publicTitle,
                category = category(content),
                timeoutMs = LiveContentModel.timeoutMs(content),
                requestPromotion = promotes,
            )
        }

        private fun category(content: LiveContent): Category =
            if (content.countdownMs != null) Category.Stopwatch else Category.Progress

        // Every Long fits an Int after the content's check.
        private fun progressOf(progress: Progress, styled: Boolean): PlanProgress = when {
            progress == Progress.None -> PlanProgress.None
            styled -> styledBar(progress)
            else -> plainBar(progress)
        }

        private fun styledBar(progress: Progress): PlanProgress = when (progress) {
            Progress.None -> PlanProgress.None
            Progress.Indeterminate -> PlanProgress.Styled(0, true, emptyList(), emptyList())
            is Progress.Determinate -> PlanProgress.Styled(
                progress.value.toInt(), false,
                listOf(PlanSegment(progress.max.toInt(), null)), emptyList(),
            )
            is Progress.Journey -> PlanProgress.Styled(
                progress.value.toInt(), false,
                progress.segments.map { PlanSegment(it.length.toInt(), argb(it.color)) },
                progress.points.map { PlanPoint(it.position.toInt(), argb(it.color)) },
            )
        }

        private fun plainBar(progress: Progress): PlanProgress = when (progress) {
            Progress.None -> PlanProgress.None
            Progress.Indeterminate -> PlanProgress.Plain(0, 0, true)
            is Progress.Determinate ->
                PlanProgress.Plain(progress.max.toInt(), progress.value.toInt(), false)
            is Progress.Journey -> PlanProgress.Plain(
                progress.segments.sumOf { it.length }.toInt(), progress.value.toInt(), false,
            )
        }

        /** `0xRRGGBBAA` to Android's `0xAARRGGBB`. */
        private fun argb(rgba: Long): Int {
            val red = (rgba shr 24) and 0xFF
            val green = (rgba shr 16) and 0xFF
            val blue = (rgba shr 8) and 0xFF
            val alpha = rgba and 0xFF
            return ((alpha shl 24) or (red shl 16) or (green shl 8) or blue).toInt()
        }
    }
}
