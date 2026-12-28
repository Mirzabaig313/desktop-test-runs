package dev.framebind.composetwin

import android.annotation.TargetApi
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

class LiveUpdateController(
    context: Context,
    private val platformLevel: Int = Build.VERSION.SDK_INT,
) {
    private val notifications = LiveUpdateNotifications(context.applicationContext)
    private val worker = LiveWorker()

    var stateLine by mutableStateOf(LiveUpdateModel.NOT_STARTED)
        private set

    var accessLine by mutableStateOf(LiveUpdateModel.ACCESS_UNREAD)
        private set

    var pageLine by mutableStateOf(LiveUpdateModel.PAGE_UNOPENED)
        private set

    var autoOn by mutableStateOf(false)
        private set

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
        notifications.cancelAll()
    }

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

    fun advance() {
        val choice = lock
        submitJob { flow.advance(choice) }
    }

    fun end() = submitJob(flow::end)

    fun endAll() = submitJob(flow::endAll)

    fun toggleAuto() {
        if (autoOn) {
            autoOn = false
            submitJob(flow::stopAuto)
        } else {
            autoOn = true
            submitJob(flow::startAuto)
        }
    }

    fun checkAccess() {
        submitJob { showAccess(permissionGranted = true) }
    }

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

    fun openPromotionSettings(start: (Intent) -> Unit, packageName: String) {
        pageLine = LiveUpdateModel.openSettings(platformLevel) {
            start(settingsIntent(packageName))
        }.line
    }

    @TargetApi(Build.VERSION_CODES.BAKLAVA)
    private fun settingsIntent(packageName: String): Intent =
        Intent(Settings.ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, packageName)

    fun close() {
        flow.close()
        worker.close()
    }

    private fun onAnswerThread(job: () -> Unit) {
        if (platformLevel >= RUNTIME_PERMISSION_API) job() else submitJob(job)
    }

    private fun submitJob(job: () -> Unit) {
        worker.execute { job() }
    }

    private companion object {
        const val RUNTIME_PERMISSION_API = 33
    }
}
