package dev.framebind.plugin.notifications

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock

/**
 * [Alarms] on the platform's `AlarmManager`: one inexact alarm for each id, which needs no
 * permission (`AlarmManager.setAndAllowWhileIdle`). It counts the time since the phone started, so
 * a clock that is set again moves none.
 *
 * **What an app may count on:** a notification never comes before its time, and "at about this
 * time" is all that Android promises. How late it can be, by `AlarmManagerService`
 * (android-11.0.0_r1 to android-16.0.0_r4):
 *
 * - One of less than 5 s comes after 5 s. One of 5 s to under 10 s comes at its time.
 * - One of 10 s or more comes up to 3/4 of its delay late: 9 s for one of 12 s, which phones do
 *   use, and 45 minutes for one of an hour. From Android 12 on that ends at an hour; Android 11 has
 *   no such end, so one of a day can be 18 hours late there.
 * - While the phone idles deeply Android 11 lets one alarm of the app through every 9 minutes, and
 *   Android 12 and later 7 in an hour. The others wait.
 * - On Android 11 two alarms of the app are 5 s apart also while the phone is awake, so 24 of one
 *   moment take 2 minutes.
 * - The app's standby bucket and the battery saver can hold one back longer.
 *
 * An alarm is known by its [PendingIntent]: this app, [ScheduledReceiver] and the id. So a later
 * run finds the one of an earlier run, with no list. The intent carries the notification's texts,
 * which lie in the memory of the system's process until the alarm fires or is cancelled. A restart
 * of the phone and a force stop of the app drop the alarm with them.
 */
internal class AndroidAlarms(private val context: Context) : Alarms {
    private val manager: AlarmManager = context.getSystemService(AlarmManager::class.java)

    override fun set(id: Int, mark: Long, afterMs: Long, message: ByteArray) {
        val intent = intent()
            .putExtra(ScheduledReceiver.EXTRA_MARK, mark)
            .putExtra(ScheduledReceiver.EXTRA_MESSAGE, message)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_CANCEL_CURRENT
        manager.setAndAllowWhileIdle(
            AlarmManager.ELAPSED_REALTIME_WAKEUP,
            SystemClock.elapsedRealtime() + afterMs,
            PendingIntent.getBroadcast(context, id, intent, flags),
        )
    }

    /**
     * The intent goes first: without it the alarm shows nothing, whatever becomes of the second
     * call.
     */
    override fun cancel(id: Int) {
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE
        val operation = PendingIntent.getBroadcast(context, id, intent(), flags) ?: return
        operation.cancel()
        manager.cancel(operation)
    }

    /** Explicit: it names the receiver's class, and no other app can take it. */
    private fun intent() = Intent(context, ScheduledReceiver::class.java)
}
