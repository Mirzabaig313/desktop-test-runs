package dev.framebind.host

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** The action of the clear alarm's intent; the receiver ignores any other. */
internal const val ACTION_CLEAR_CLIPBOARD = "dev.framebind.host.CLEAR_CLIPBOARD"

/** The intent's `long` extra: the sensitive clip's `ClipDescription.getTimestamp()`. */
internal const val EXTRA_CLIP_TIMESTAMP = "dev.framebind.host.CLIP_TIMESTAMP"

/** The one request code of the clear alarm: a later copy's alarm replaces an earlier one. */
internal const val CLEAR_ALARM_REQUEST_CODE = 1

/**
 * The clipboard clear that comes from the alarm `Clipboard.copy` sets, when the app has not
 * been in front for 60 s: the alarm starts or thaws the process, and this receiver runs the
 * same clear [Clipboard] runs, blind when the clipboard cannot be read. Declared in `:host`'s
 * manifest with `exported="false"`, so only this app's own `PendingIntent` reaches it. Runs on
 * the main thread. Keeps no state and logs nothing (the timestamp is not secret and is not
 * printed).
 */
class ClipClearReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        clearFromAlarmIntent(intent.action, intent.getLongExtra(EXTRA_CLIP_TIMESTAMP, 0L)) {
            Clipboard.clearFromAlarm(context, it)
        }
    }
}

/**
 * [ClipClearReceiver]'s decision, apart from the Android types: `clear` gets the timestamp of
 * an intent with the clear action, and nothing else does.
 */
internal fun clearFromAlarmIntent(action: String?, timestamp: Long, clear: (Long) -> Unit) {
    if (action == ACTION_CLEAR_CLIPBOARD) clear(timestamp)
}

/** The alarm service as [ClipClearPolicy] uses it: an inexact `ELAPSED_REALTIME` alarm. */
internal class SystemClearAlarm(context: Context) : ClearAlarm {
    private val context = context.applicationContext
    private val manager = this.context.getSystemService(AlarmManager::class.java)

    override fun set(atElapsedMs: Long, timestamp: Long) {
        val intent = clearIntent().putExtra(EXTRA_CLIP_TIMESTAMP, timestamp)
        // UPDATE_CURRENT: the earlier alarm's intent is the same one, so its extra is replaced.
        val pending = PendingIntent.getBroadcast(
            context,
            CLEAR_ALARM_REQUEST_CODE,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        // Inexact: no permission, and the system picks the moment within its window.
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
