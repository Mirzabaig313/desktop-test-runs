package dev.framebind.composetwin

import android.annotation.TargetApi
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * The Live update page's Android side: Compose state for the lines, a worker thread, and the
 * platform's notification classes, around [LiveFlow], which holds the decisions. The page's
 * buttons call it on the main thread. The notification calls run on the [LiveWorker] thread, as
 * the Live Updates plugin runs its calls on `plugin-bg`, with the plugin's own exceptions: the
 * constructor's `cancelAll` and [close] run on the main thread (the plugin's `onAttach` and
 * `onDetach`), and so does the permission answer from API 33 (the plugin reads the two settings
 * in the permission result, on main). The pacing is the plugin's: one show in flight, the latest
 * waiting, and the answer [LiveUpdateModel.MIN_UPDATE_INTERVAL_MS] after the post. The page reads
 * only the lines below, which are Compose state. Nothing is logged and no text is kept: the
 * strings are the model's fixed ones.
 */
class LiveUpdateController(
    context: Context,
    private val platformLevel: Int = Build.VERSION.SDK_INT,
) {
    private val notifications = LiveUpdateNotifications(context.applicationContext)
    private val worker = LiveWorker()

    /** The state line: what the live update reports, or what the empty page says. */
    var stateLine by mutableStateOf(LiveUpdateModel.NOT_STARTED)
        private set

    /** The access line. */
    var accessLine by mutableStateOf(LiveUpdateModel.ACCESS_UNREAD)
        private set

    /** The promotion settings line. */
    var pageLine by mutableStateOf(LiveUpdateModel.PAGE_UNOPENED)
        private set

    /** Whether "Advance every second" is on. */
    var autoOn by mutableStateOf(false)
        private set

    /** The lock-screen mode of the next start and the next steps. Main thread. */
    var lock by mutableStateOf(LockChoice.HIDDEN)

    private val flow = LiveFlow(
        notifications,
        platformLevel,
        { lock },
        worker::schedule,
        { stateLine = it },
        { autoOn = it },
    )

    init {
        // Removes any notification a former process left, as the plugin's `onAttach` does.
        notifications.cancelAll()
    }

    /**
     * Main thread. Starts [sample] when the permission answer is [granted] and the app's
     * notifications are on; the plugin reads the setting in the permission result.
     */
    fun startAfter(sample: Sample, granted: Boolean) {
        val choice = lock
        onAnswerThread {
            val access = LiveAccess.read(notifications, platformLevel, granted)
            submitJob {
                if (access.notificationsOn) {
                    flow.start(sample, choice)
                } else {
                    flow.refuse(Refusal.NOTIFICATIONS_OFF.line)
                }
            }
        }
    }

    /** Main thread. Moves the bar one step and sends the update; a countdown has no bar. */
    fun advance() {
        val choice = lock
        submitJob { flow.advance(choice) }
    }

    /** Main thread. Ends the live update, if any. */
    fun end() = submitJob(flow::end)

    /** Main thread. Cancels the notification the page knows; the live update stays, ended. */
    fun endAll() = submitJob(flow::endAll)

    /** Main thread. The tap on "Advance every second". */
    fun toggleAuto() {
        if (autoOn) {
            autoOn = false
            submitJob(flow::stopAuto)
        } else {
            autoOn = true
            submitJob(flow::startAuto)
        }
    }

    /** Main thread. Reads what the phone allows into the access line, on the worker. */
    fun checkAccess() {
        submitJob { showAccess(permissionGranted = true) }
    }

    /**
     * Main thread. Reads the access line after a permission request that [permissionGranted]
     * answers; the app's notification setting still decides.
     */
    fun answerAccess(permissionGranted: Boolean) {
        onAnswerThread { showAccess(permissionGranted) }
    }

    private fun showAccess(permissionGranted: Boolean) {
        val access = LiveAccess.read(notifications, platformLevel, permissionGranted)
        accessLine = LiveUpdateModel.accessText(
            access.notificationsOn,
            access.promotion,
            platformLevel,
        )
    }

    /** Main thread. Opens Android's promotion settings through [start], below API 36 never. */
    fun openPromotionSettings(start: (Intent) -> Unit, packageName: String) {
        pageLine = LiveUpdateModel.openSettings(platformLevel) {
            start(settingsIntent(packageName))
        }.line
    }

    // The page exists from API 36; openSettings checked the level before this runs.
    @TargetApi(Build.VERSION_CODES.BAKLAVA)
    private fun settingsIntent(packageName: String): Intent =
        Intent(Settings.ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, packageName)

    /** Main thread. The page left the screen: cancels the notification and stops the thread. */
    fun close() {
        flow.close()
        worker.close()
    }

    /**
     * Runs [job] where the plugin reads the permission answer: on the main thread from API 33,
     * where the permission result arrives, and on the worker below, where there is no request.
     */
    private fun onAnswerThread(job: () -> Unit) {
        if (platformLevel >= RUNTIME_PERMISSION_API) job() else submitJob(job)
    }

    /**
     * Runs [job] on the worker. A job past the queue's bound, or after [close], is dropped: a
     * person taps far less often than the bound allows.
     */
    private fun submitJob(job: () -> Unit) {
        worker.execute { job() }
    }

    private companion object {
        /** `POST_NOTIFICATIONS` is a runtime permission from API 33. */
        const val RUNTIME_PERMISSION_API = 33
    }
}
