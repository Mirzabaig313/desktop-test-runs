package dev.framebind.composetwin

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

object ClipboardCopy {
    private val handler = Handler(Looper.getMainLooper())
    private var stamp = 0L
    private var pending: Runnable? = null

    var state by mutableStateOf(ClipState.NONE)
        private set

    fun copy(context: Context) {
        val app = context.applicationContext
        val manager = app.getSystemService(ClipboardManager::class.java) ?: return
        val clip = ClipData.newPlainText("", ClipboardModel.TEST_SECRET)
        if (ClipboardModel.marksSensitive(Build.VERSION.SDK_INT)) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            }
        }
        manager.setPrimaryClip(clip)
        stamp = manager.primaryClipDescription?.timestamp ?: 0L
        pending?.let(handler::removeCallbacks)
        val task = Runnable { clearIfDue(manager) }
        pending = task
        handler.postDelayed(task, ClipboardModel.CLEAR_AFTER_MS)
        state = ClipState.COPIED
    }

    private fun clearIfDue(manager: ClipboardManager) {
        pending = null
        val clear = ClipboardModel.shouldClear(stamp, manager.primaryClipDescription?.timestamp)
        if (clear) manager.clearPrimaryClip()
        state = ClipboardModel.stateAfterTimer(clear)
    }
}
