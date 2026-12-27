package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.Visibility

/** The notification's category: `CATEGORY_PROGRESS`, or `CATEGORY_STOPWATCH` for a countdown. */
internal enum class Category { Progress, Stopwatch }

/** A segment of the platform's progress bar; [argb] is null when the content gives no colour. */
internal class PlanSegment(val length: Int, val argb: Int?)

/** A point of the platform's progress bar. */
internal class PlanPoint(val position: Int, val argb: Int?)

/** The bar of a notification. */
internal sealed interface PlanProgress {
    /** No bar. */
    data object None : PlanProgress

    /** `setProgress(max, value, indeterminate)`: the standard style, API 30 to 35. */
    class Plain(val max: Int, val value: Int, val indeterminate: Boolean) : PlanProgress

    /** `Notification.ProgressStyle`, API 36 and later. */
    class Styled(
        val value: Int,
        val indeterminate: Boolean,
        val segments: List<PlanSegment>,
        val points: List<PlanPoint>,
    ) : PlanProgress
}

/**
 * What to post for one show, as plain values: the Android code of [Notifications] only applies
 * it. Building the plan in plain Kotlin lets the JVM tests check the version branches, the
 * lock-screen mapping, the timeout and that no colour is set, none of which a faked
 * `Notification` could show. The texts leave the app; [toString] prints none.
 */
internal class NotificationPlan(
    val title: String,
    val text: String?,
    /** The status chip's text; null below API 36, which has no chip text. */
    val chipText: String?,
    val progress: PlanProgress,
    /** The time left, in ms, for a system-drawn chronometer; null for no countdown. */
    val countdownMs: Long?,
    val visibility: Visibility,
    /** The public version's title; null for none. */
    val publicTitle: String?,
    val category: Category,
    val timeoutMs: Long,
    /** Whether to put the promotion request into the extras: API 36 and later. */
    val requestPromotion: Boolean,
) {
    /** Lengths and kinds only. */
    override fun toString(): String =
        "NotificationPlan(titleBytes=${OutsideText.utf8Length(title)}, " +
            "text=${text != null}, chip=${chipText != null}, " +
            "progress=${progress.javaClass.simpleName}, countdown=${countdownMs != null}, " +
            "visibility=$visibility, publicTitle=${publicTitle != null}, category=$category, " +
            "timeoutMs=$timeoutMs, requestPromotion=$requestPromotion)"

    companion object {
        /** The API level that has `ProgressStyle`, the chip text and the promotion request. */
        const val PROMOTION_API = 36

        /**
         * The plan for [content], which came [waitedMs] ago, on a phone at API level
         * [platformLevel].
         */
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

        // Every Long below is within MAX_PROGRESS, which the content's check holds to an Int.
        private fun progressOf(progress: Progress, styled: Boolean): PlanProgress = when {
            progress == Progress.None -> PlanProgress.None
            styled -> styledBar(progress)
            else -> plainBar(progress)
        }

        /** API 36 and later: the bar as `ProgressStyle` holds it. */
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

        /** API 30 to 35: the bar as `setProgress` holds it; a journey is its sum and value. */
        private fun plainBar(progress: Progress): PlanProgress = when (progress) {
            Progress.None -> PlanProgress.None
            Progress.Indeterminate -> PlanProgress.Plain(0, 0, true)
            is Progress.Determinate ->
                PlanProgress.Plain(progress.max.toInt(), progress.value.toInt(), false)
            is Progress.Journey -> PlanProgress.Plain(
                progress.segments.sumOf { it.length }.toInt(), progress.value.toInt(), false,
            )
        }

        /** `0xRRGGBBAA` on the wire to Android's `0xAARRGGBB`. */
        private fun argb(rgba: Long): Int {
            val red = (rgba shr 24) and 0xFF
            val green = (rgba shr 16) and 0xFF
            val blue = (rgba shr 8) and 0xFF
            val alpha = rgba and 0xFF
            return ((alpha shl 24) or (red shl 16) or (green shl 8) or blue).toInt()
        }
    }
}
