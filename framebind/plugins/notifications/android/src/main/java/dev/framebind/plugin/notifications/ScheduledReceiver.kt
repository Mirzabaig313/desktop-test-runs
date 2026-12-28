package dev.framebind.plugin.notifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import kotlin.concurrent.thread

/**
 * Started by an alarm, also when the app is closed. Hands it to [Notices.alarmFired] on its own
 * thread, as posting takes several binder calls. `goAsync` keeps the process and wake lock until
 * the post is done. Not exported.
 */
internal class ScheduledReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val message = intent.getByteArrayExtra(EXTRA_MESSAGE) ?: return
        val mark = intent.getLongExtra(EXTRA_MARK, ScheduleMarks.NO_MARK)
        val app = context.applicationContext
        val broadcast = goAsync()
        thread(isDaemon = true, name = THREAD_NAME) {
            AndroidNotices.of(app).alarmFired(mark, message) { broadcast?.finish() }
        }
    }

    internal companion object {
        const val THREAD_NAME = "framebind-notice-alarm"

        const val EXTRA_MARK = "mark"

        const val EXTRA_MESSAGE = "message"
    }
}
