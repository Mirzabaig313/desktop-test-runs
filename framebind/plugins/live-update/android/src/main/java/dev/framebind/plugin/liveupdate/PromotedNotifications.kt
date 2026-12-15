package dev.framebind.plugin.liveupdate

import android.annotation.TargetApi
import android.app.Notification
import android.os.Build
import android.os.Bundle

/**
 * The part of a notification only API 36 and later has: the progress style, the chip text and the
 * promotion request. It sits in an object of its own so that no class below API 36 loads a
 * reference to `ProgressStyle` by verifying [AndroidNotifications]; [apply] is called only for a
 * plan that [NotificationPlan.requestPromotion] marks, which the plan sets from the API level.
 * `@TargetApi` is the platform's marker (AndroidX's `@RequiresApi` would be a dependency). Checked
 * on a device.
 */
@TargetApi(Build.VERSION_CODES.BAKLAVA)
internal object PromotedNotifications {
    /**
     * `Notification.EXTRA_REQUEST_PROMOTED_ONGOING` of Android 16 QPR2 (version 36.1), which the
     * installed API 36 stubs lack. `Notification.Builder.setRequestPromotedOngoing` writes this
     * key and nothing else; an older Android has no reader for it. The plugin sets no colour:
     * a phone without the 36.1 behaviour shows a plain ongoing notification with no chip.
     */
    const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"

    /** Adds the progress style, the chip text and the promotion request to [builder]. */
    fun apply(builder: Notification.Builder, plan: NotificationPlan) {
        (plan.progress as? PlanProgress.Styled)?.let { builder.setStyle(progressStyle(it)) }
        plan.chipText?.let { builder.setShortCriticalText(it) }
        builder.addExtras(Bundle().apply { putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true) })
    }

    private fun progressStyle(bar: PlanProgress.Styled): Notification.ProgressStyle {
        val segments = bar.segments.map { segment ->
            val platform = Notification.ProgressStyle.Segment(segment.length)
            segment.argb?.let { platform.setColor(it) }
            platform
        }
        val points = bar.points.map { point ->
            val platform = Notification.ProgressStyle.Point(point.position)
            point.argb?.let { platform.setColor(it) }
            platform
        }
        return Notification.ProgressStyle()
            .setStyledByProgress(true)
            .setProgress(bar.value)
            .setProgressIndeterminate(bar.indeterminate)
            .setProgressSegments(segments)
            .setProgressPoints(points)
    }
}
