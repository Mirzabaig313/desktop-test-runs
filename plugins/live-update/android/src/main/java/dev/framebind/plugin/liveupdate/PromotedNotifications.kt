package dev.framebind.plugin.liveupdate

import android.annotation.TargetApi
import android.app.Notification
import android.os.Build
import android.os.Bundle

/**
 * What only API 36 has. A separate object so that older versions never load `ProgressStyle` when
 * verifying [AndroidNotifications]. Checked on a device.
 */
@TargetApi(Build.VERSION_CODES.BAKLAVA)
internal object PromotedNotifications {
    /**
     * `Notification.EXTRA_REQUEST_PROMOTED_ONGOING` of Android 16 QPR2 (36.1), missing from the API
     * 36 stubs; `setRequestPromotedOngoing` only writes this key. Without the 36.1 behaviour the
     * phone shows a plain ongoing notification with no chip.
     */
    const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"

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
