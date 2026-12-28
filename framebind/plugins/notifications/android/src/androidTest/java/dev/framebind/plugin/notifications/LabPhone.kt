package dev.framebind.plugin.notifications

import android.app.ActivityOptions
import android.app.Instrumentation
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.os.DeadObjectException
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.service.notification.StatusBarNotification
import dev.framebind.host.plugin.PostGate
import java.io.File

/** Fixed words and numbers, no notification text or path. */
internal class LabFailure(message: String) : Exception(message)

/** The phone cannot do what the test needs; not a plugin failure. */
internal class LabSkip(message: String) : Exception(message)

internal fun check(holds: Boolean, message: () -> String) {
    if (!holds) throw LabFailure(message())
}

internal class AppState(from: Bundle) {
    val pid = from.getInt(LabApp.PID)
    val creations = from.getInt(LabApp.CREATIONS)
    val isOpen = from.getBoolean(LabApp.IS_OPEN)
    val isResumed = from.getBoolean(LabApp.IS_RESUMED)

    val taps: List<Tap> = checkNotNull(from.getLongArray(LabApp.TAPS)).toList().chunked(2)
        .map { Tap(it[0].toInt(), it[1]) }
}

/**
 * The phone as the tests use it, from the instrumentation's process. Only [send] and [held] are
 * safe from any thread.
 */
internal class LabPhone(private val instrumentation: Instrumentation) {
    val context: Context = instrumentation.targetContext
    val manager: NotificationManager = context.getSystemService(NotificationManager::class.java)
    val packageName: String = context.packageName

    /** Split at spaces, without shell or quotes. */
    fun shell(command: String): String {
        val pipe = instrumentation.uiAutomation.executeShellCommand(command)
        return ParcelFileDescriptor.AutoCloseInputStream(pipe).bufferedReader()
            .use { it.readText() }
    }

    fun countLines(command: String, holds: (String) -> Boolean): Int {
        val pipe = instrumentation.uiAutomation.executeShellCommand(command)
        return ParcelFileDescriptor.AutoCloseInputStream(pipe).bufferedReader()
            .useLines { lines -> lines.count(holds) }
    }

    /** For a command the phone may not have, which then gives no output. */
    fun shellIfThere(command: String): String = shell("sh -c " + oneWord(command))

    /**
     * Null if it cannot run as the shell user. Test Lab's virtual phones give a root shell here.
     */
    fun asShellUser(command: String): String? {
        val isShell = shell("id -u").trim() == SHELL_UID
        val user = if (isShell) "" else "su $SHELL_UID "
        if (saidOf("${user}id -u").trim() != SHELL_UID) return null
        return saidOf(user + command)
    }

    /** The system returns only the first stream. */
    private fun saidOf(command: String): String = shell("sh -c (${oneWord(command)})2>&1")

    /** The system splits at spaces and knows no quotes. */
    private fun oneWord(command: String) = command.replace(" ", "\${IFS}")

    fun state() = AppState(LabApp.ask(context, LabApp.STATE, null, null))

    fun open() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            shell("pm grant $packageName android.permission.POST_NOTIFICATIONS")
        }
        check(manager.areNotificationsEnabled()) { "the notifications are off" }
        if (state().let { it.isResumed && it.isOpen }) return
        shell("input keyevent KEYCODE_WAKEUP")
        shell("wm dismiss-keyguard")
        shell(
            "am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER" +
                " -n $packageName/${LabActivity::class.java.name}",
        )
        check(waitFor(OPEN_MS) { state().let { it.isResumed && it.isOpen } }) {
            "the app did not open"
        }
        SystemClock.sleep(LISTENS_MS)
    }

    /**
     * Ends the activity, then the process, as Android does. Also when Android delays `onDestroy`,
     * which it can for 10 s.
     */
    fun end(): Int {
        val pid = state().pid
        LabApp.ask(context, LabApp.FINISH, null, null)
        waitFor(DESTROY_MS) { !state().isOpen }
        try {
            LabApp.ask(context, LabApp.KILL, null, null)
        } catch (e: DeadObjectException) {
        }
        check(waitFor(OPEN_MS) { !File("/proc/$pid").exists() }) { "the process did not end" }
        return pid
    }

    fun leaveAsItWas() {
        LabApp.ask(context, LabApp.FINISH, null, null)
        manager.notificationChannels.map { it.id }
            .filter { it == LIVE_TAG || it.startsWith(PostPlan.CHANNEL_PREFIX) }
            .forEach(manager::deleteNotificationChannel)
    }

    fun restart(isNewFirst: Boolean): Boolean {
        val order = if (isNewFirst) LabApp.NEW_FIRST else null
        return LabApp.ask(context, LabApp.RESTART, order, null).getBoolean(LabApp.ANSWER)
    }

    fun callsHaveEnded(): Boolean =
        LabApp.ask(context, LabApp.ENDED, null, null).getBoolean(LabApp.ANSWER)

    fun send(vararg calls: LabCall, waitMs: Long = 0): List<String> {
        val extras = Bundle()
        extras.putIntArray(LabApp.PLUGINS, calls.map { it.plugin }.toIntArray())
        extras.putIntArray(LabApp.METHODS, calls.map { it.method }.toIntArray())
        calls.forEachIndexed { at, call -> extras.putByteArray(LabApp.PAYLOAD + at, call.payload) }
        extras.putLong(LabApp.WAIT, waitMs)
        val answers = LabApp.ask(context, LabApp.SEND, null, extras)
        return checkNotNull(answers.getStringArray(LabApp.ANSWERS)).toList()
    }

    /**
     * A show is posted on return or a little later, up to 250 ms for each one ahead at the gate.
     * Its answer comes later.
     */
    fun show(id: Int, notice: LabNotice) = shown(send(LabMessages.show(id, notice)).single())

    fun shown(answer: String) = check(answer == PluginRunner.WAITING || answer == SHOWN) {
        "a show said $answer"
    }

    fun make(call: LabCall) = made(send(call, waitMs = ANSWER_MS).single())

    fun made(answer: String) = check(answer == DONE || answer == SHOWN) { "a call said $answer" }

    fun held(): List<StatusBarNotification> =
        manager.activeNotifications.filter { it.tag in TAGS }

    fun ids(): Set<Int> = held().filter { it.tag == NOTICE_TAG }.map { it.id }.toSet()

    fun held(id: Int): StatusBarNotification? =
        held().firstOrNull { it.tag == NOTICE_TAG && it.id == id }

    fun awaitHeld(id: Int, waitMs: Long = LIST_MS): StatusBarNotification {
        var found: StatusBarNotification? = null
        waitFor(waitMs) { held(id).also { found = it } != null }
        return found ?: throw LabFailure("$id is not there")
    }

    fun awaitIds(vararg ids: Int) {
        val wanted = ids.toSet()
        check(waitFor(LIST_MS + ids.size * PostGate.MIN_GAP_MS) { ids() == wanted }) {
            "${ids().size} there in place of ${wanted.size}"
        }
    }

    /** Checked twice, 3 s apart. A group summary Android added must be gone too. */
    fun nothingIsLeft() {
        awaitNone()
        SystemClock.sleep(LATER_MS)
        val all = manager.activeNotifications
        val own = all.count { it.tag in TAGS }
        check(all.isEmpty()) { "left: $own of the plugins, ${all.size - own} of Android" }
    }

    fun awaitNone() = check(waitFor(LIST_MS) { held().isEmpty() }) {
        "${held().size} there in place of none"
    }

    /** With the right to open an activity, as the shade does. */
    @Suppress("DEPRECATION") // The newer names came with API 36.
    fun tap(intent: PendingIntent) {
        val options = ActivityOptions.makeBasic()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            options.setPendingIntentBackgroundActivityStartMode(
                ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED,
            )
        }
        intent.send(context, 0, null, null, null, null, options.toBundle())
    }

    companion object {
        const val NOTICE_TAG = AndroidPoster.TAG

        const val LIVE_TAG = "framebind.live_update"
        val TAGS = setOf(NOTICE_TAG, LIVE_TAG)

        const val DONE = PluginRunner.OK
        const val SHOWN = PluginRunner.OK + "00"
        const val ANSWER_MS = 5_000L

        const val LATER_MS = 3_000L
        private const val SHELL_UID = "2000"
        private const val LIST_MS = 3_000L
        private const val OPEN_MS = 10_000L
        private const val DESTROY_MS = 4_000L
        private const val LISTENS_MS = 400L

        fun waitFor(waitMs: Long, holds: () -> Boolean): Boolean {
            val end = SystemClock.elapsedRealtime() + waitMs
            while (!holds()) {
                if (SystemClock.elapsedRealtime() > end) return false
                SystemClock.sleep(POLL_MS)
            }
            return true
        }

        private const val POLL_MS = 20L
    }
}

internal fun StatusBarNotification.title(): String? = notification.title()

internal fun Notification.title(): String? =
    extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()
