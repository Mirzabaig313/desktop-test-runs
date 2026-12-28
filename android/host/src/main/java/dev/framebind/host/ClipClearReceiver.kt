package dev.framebind.host

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

internal const val ACTION_CLEAR_CLIPBOARD = "dev.framebind.host.CLEAR_CLIPBOARD"

/** A `long`: the clip's `ClipDescription.getTimestamp()`. */
internal const val EXTRA_CLIP_TIMESTAMP = "dev.framebind.host.CLIP_TIMESTAMP"

/** One for all, so a later copy's alarm replaces an earlier one. */
internal const val CLEAR_ALARM_REQUEST_CODE = 1

/**
 * Clears a sensitive copy when the app has not been in front for 60 s. The alarm that
 * [Clipboard.copy] sets starts the process if needed. Not exported, so only this app's own
 * `PendingIntent` reaches it.
 */
class ClipClearReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        clearFromAlarmIntent(intent.action, intent.getLongExtra(EXTRA_CLIP_TIMESTAMP, 0L)) {
            Clipboard.clearFromAlarm(context, it)
        }
    }
}

/** Apart from the receiver so that a JVM test can run it. */
internal fun clearFromAlarmIntent(action: String?, timestamp: Long, clear: (Long) -> Unit) {
    if (action == ACTION_CLEAR_CLIPBOARD) clear(timestamp)
}

/** An inexact alarm, which needs no permission. */
internal class SystemClearAlarm(context: Context) : ClearAlarm {
    private val context = context.applicationContext
    private val manager = this.context.getSystemService(AlarmManager::class.java)

    override fun set(atElapsedMs: Long, timestamp: Long) {
        val intent = clearIntent().putExtra(EXTRA_CLIP_TIMESTAMP, timestamp)
        // The extra is not part of the intent's identity, so UPDATE_CURRENT has to replace it.
        val pending = PendingIntent.getBroadcast(
            context,
            CLEAR_ALARM_REQUEST_CODE,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        manager?.set(AlarmManager.ELAPSED_REALTIME, atElapsedMs, pending)
    }

    override fun cancel() {
        val pending = PendingIntent.getBroadcast(
            context,
            CLEAR_ALARM_REQUEST_CODE,
            clearIntent(),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
        ) ?: return
        manager?.cancel(pending)
        pending.cancel()
    }

    private fun clearIntent() =
        Intent(context, ClipClearReceiver::class.java).setAction(ACTION_CLEAR_CLIPBOARD)
}
