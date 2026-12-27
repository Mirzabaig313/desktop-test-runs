package dev.framebind.plugin.notifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import kotlin.concurrent.thread

/**
 * What an alarm of [AndroidAlarms] starts, also when the app is closed. It hands the alarm's two
 * extras to [Notices.alarmFired] on a thread of its own and returns; no Rust is loaded and nothing
 * is kept. The main thread is the app's UI thread, and the post is several calls to Android and, in
 * a new process, the read of one small file ([ScheduleMarks]).
 *
 * `goAsync` keeps the process and the alarm's wake lock until `finish`, which comes after the post,
 * on the gate's thread when it had to wait there. Android sends the broadcasts of one receiver one
 * after the other, so there is one thread at a time, and none is left after the post.
 *
 * It is not exported and has no intent filter, so only this app's own alarm reaches it.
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

        /** The message of a show: the id and the notification. */
        const val EXTRA_MESSAGE = "message"
    }
}
