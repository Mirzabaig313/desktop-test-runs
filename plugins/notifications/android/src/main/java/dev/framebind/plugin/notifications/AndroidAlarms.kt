package dev.framebind.plugin.notifications

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock

/**
 * One inexact alarm per id, which needs no permission. It uses the time since boot, so setting the
 * clock moves nothing.
 *
 * A notification never comes early, and Android promises only "about this time":
 * - Under 5 s comes after 5 s; 5 to 10 s comes on time.
 * - From 10 s it can be 3/4 of the delay late. From Android 12 at most an hour; Android 11 has no
 * such cap.
 * - In deep idle Android 11 allows one alarm every 9 minutes, Android 12 and later 7 an hour.
 * - On Android 11 alarms are 5 s apart even when awake.
 * - The standby bucket and battery saver can delay more.
 *
 * The intent carries the texts, which stay in the system process's memory until the alarm fires or
 * is cancelled. A reboot or force stop drops the alarm. The [PendingIntent] identifies an alarm, so
 * a later run finds it without a list.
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

    /** The intent first: without it the alarm shows nothing, even if the second call fails. */
    override fun cancel(id: Int) {
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE
        val operation = PendingIntent.getBroadcast(context, id, intent(), flags) ?: return
        operation.cancel()
        manager.cancel(operation)
    }

    /** Explicit, so no other app can take it. */
    private fun intent() = Intent(context, ScheduledReceiver::class.java)
}
