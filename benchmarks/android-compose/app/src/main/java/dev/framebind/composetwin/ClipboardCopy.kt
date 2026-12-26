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

/**
 * The platform calls of the clipboard page: the copy a native app makes and the 60 s handler on
 * the main looper that clears it. No alarm and no receiver: a handler is what a native app
 * writes, and it runs only while the process runs, which is the point of the comparison with the
 * gallery's clear (G4). The handler belongs to the process, not to the page, so it outlives a
 * trip to Home. [state] is what the app believes: after a clear it reads `CLEARED` even when
 * the system refused the write (a phone that limits clipboard writes to the foreground does,
 * without an error), so the phone's own clipboard is the evidence, by a paste.
 */
object ClipboardCopy {
    private val handler = Handler(Looper.getMainLooper())
    private var stamp = 0L
    private var pending: Runnable? = null

    var state by mutableStateOf(ClipState.NONE)
        private set

    /** Copies [ClipboardModel.TEST_SECRET], marked sensitive from API 33, and arms the handler. */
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
        // The system stamps its own copy, so the stamp is read back from it. The tap that
        // copied gave the app the focus, so the read is allowed.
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
