package dev.framebind.plugin.notifications

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.DelayedReply
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The notifications plugin's Kotlin half, channel `framebind.notifications`. The Rust crate
 * `framebind-plugin-notifications` documents the calls.
 *
 * Privacy: the texts are shown outside the app and read by apps with notification access. The
 * plugin logs none and keeps none in a field. Payloads are zero-filled once read; the `String`s
 * cannot be wiped. A secure lock screen shows nothing unless the app says otherwise, though Android
 * may show a summary with the app's name and icon.
 *
 * Scheduled texts wait in the Android system process, in the alarm's intent. No other app is given
 * them before they are posted; the system and root can read them. A reboot or force stop drops
 * them. The disk holds only an id and a number per schedule ([ScheduleMarks]).
 *
 * After a `clear` nothing stays on screen or scheduled, from this run or an earlier one. A failed
 * `clear` or `remove` is reported and retried while the process lives; Android may freeze the
 * process, which stops the retries. Attaching removes nothing.
 *
 * An activity in another process (`android:process`) is not supported.
 *
 * Calls run on one background thread in order. A post may wait up to 1.5 s at the
 * [dev.framebind.host.plugin.PostGate] without blocking other calls.
 */
class NotificationsPlugin internal constructor(
    private val makePlatform: (PluginHost) -> NoticePlatform,
) : Plugin {
    constructor() : this({ host -> androidPlatform(host) })

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private class Session(val host: PluginHost, val platform: NoticePlatform) {
        val notices = platform.notices

        /** Set before cancelling, so an overlapping post goes again. */
        @Volatile var isOver = false

        /** One object, as [PendingTap.unlisten] compares identity. */
        val onTap: (Tap) -> Boolean = { host.emit(NoticeWire.TAPPED, NoticeWire.tapped(it)) }
    }

    @Volatile private var session: Session? = null

    override fun onAttach(host: PluginHost) {
        session = Session(host, makePlatform(host))
    }

    /** A `clear` or `remove` that never ran is still owed, and [onDetach] does it. */
    override fun onUnrun(call: PluginCall) {
        val notices = session?.notices ?: return
        try {
            when (call.method) {
                NoticeWire.REMOVE -> notices.owe(listOf(NoticeRequests.readRemove(call.payload)))
                NoticeWire.CLEAR -> {
                    NoticeRequests.readEmpty(call.payload)
                    notices.owe(NoticeRequests.EVERY_ID)
                }
            }
        } catch (e: DecodeException) {
            return
        } catch (e: RequestRefusal) {
            return
        }
    }

    /** Removes only what is still owed, without waiting for any call. */
    override fun onDetach() {
        val current = session ?: return
        current.isOver = true
        current.platform.taps.unlisten(current.onTap)
        current.notices.cancelOwed()
    }

    /** The tap that started the app is delivered now. */
    override fun onListen() {
        session?.let { it.platform.taps.listen(it.onTap) }
    }

    override fun onUnlisten() {
        session?.let { it.platform.taps.unlisten(it.onTap) }
    }

    /** A plugin error carries the exception's class name only. */
    override fun onCall(call: PluginCall) {
        val current = session ?: return call.error(ERROR_FAILED, "detached")
        try {
            dispatch(call, current)
        } catch (e: DecodeException) {
            call.badMessage()
        } catch (e: RequestRefusal) {
            call.badMessage()
        }
    }

    private fun dispatch(call: PluginCall, current: Session) {
        when (call.method) {
            NoticeWire.SHOW -> show(call, current)
            NoticeWire.SCHEDULE -> schedule(call, current)
            NoticeWire.REMOVE -> {
                val id = reading(call, NoticeRequests::readRemove)
                current.notices.remove(listOf(id))
                call.reply()
            }
            NoticeWire.CLEAR -> {
                reading(call, NoticeRequests::readEmpty)
                current.notices.remove(NoticeRequests.EVERY_ID)
                call.reply()
            }
            NoticeWire.ACCESS -> access(call, current)
            NoticeWire.REQUEST_ACCESS -> requestAccess(call, current)
            NoticeWire.OPEN_SETTINGS -> openSettings(call, current)
            NoticeWire.ABILITIES -> abilities(call, current)
            else -> call.unknownMethod()
        }
    }

    /**
     * Zero-fills at once. The bridge would do it only at the answer, over a second later for a
     * show.
     */
    private fun <T> reading(call: PluginCall, read: (ByteArray) -> T): T =
        try {
            read(call.payload)
        } finally {
            call.payload.fill(0)
        }

    /** Returns before a gated post, so that a following `clear` can overtake it. */
    private fun show(call: PluginCall, current: Session) {
        val request = reading(call, NoticeRequests::readShow)
        val plan = PostPlan.of(request.notice)
        current.notices.show(request.id, plan, { current.isOver }) { outcome, failure ->
            if (failure != null) {
                call.error(ERROR_FAILED, failure.javaClass.simpleName)
            } else {
                shown(call, current, outcome)
            }
        }
    }

    /** A refused one used none of the system's rate limit, so it is answered at once. */
    private fun shown(call: PluginCall, current: Session, outcome: Int) {
        val reply = NoticeWire.outcomeReply(outcome)
        if (outcome != NoticeWire.OUTCOME_DONE) return call.reply(reply)
        DelayedReply.replyAfterInterval(
            call, current.host, NoticeRequests.MIN_SHOW_INTERVAL_MS, reply,
        )
    }

    private fun schedule(call: PluginCall, current: Session) {
        val request = reading(call, NoticeRequests::readSchedule)
        val outcome = try {
            val plan = PostPlan.of(request.notice)
            current.notices.schedule(request.id, request.afterMs, plan, request.message) {
                current.isOver
            }
        } finally {
            request.message.fill(0)
        }
        call.reply(NoticeWire.outcomeReply(outcome))
    }

    private fun access(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        val state = if (current.platform.level < RUNTIME_PERMISSION_API) {
            PermissionState.GRANTED
        } else {
            current.host.permissionState(POST_NOTIFICATIONS)
        }
        call.reply(accessReply(current, state))
    }

    /** Below API 33 there is nothing to request. */
    private fun requestAccess(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        if (current.platform.level < RUNTIME_PERMISSION_API) {
            return call.reply(accessReply(current, PermissionState.GRANTED))
        }
        current.host.requestPermissionState(POST_NOTIFICATIONS) { state ->
            call.reply(accessReply(current, state))
        }
    }

    /** With the permission granted but notifications off, only the settings help. */
    private fun accessReply(current: Session, permission: Int): ByteArray {
        val isOff = permission == PermissionState.GRANTED && !current.notices.areEnabled()
        return NoticeWire.accessReply(if (isOff) PermissionState.BLOCKED else permission)
    }

    private fun openSettings(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        current.platform.mainThread.post { openSettingsPage(call, current) }
    }

    /** False when no activity shows the page. */
    private fun openSettingsPage(call: PluginCall, current: Session) {
        if (current.isOver) return
        try {
            current.platform.settings.open()
            call.reply(NoticeWire.openedReply(true))
        } catch (e: ActivityNotFoundException) {
            call.reply(NoticeWire.openedReply(false))
        } catch (e: RuntimeException) {
            call.error(ERROR_FAILED, e.javaClass.simpleName)
        }
    }

    private fun abilities(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        val abilities = Abilities(
            hidesOnLockScreen = true,
            schedulesWhileClosed = true,
            tellsPlaceOfTap = true,
            reportsWhenOff = true,
            asksPermission = current.platform.level >= RUNTIME_PERMISSION_API,
        )
        call.reply(NoticeWire.abilitiesReply(abilities))
    }

    companion object {
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = NoticeWire.CHANNEL

        const val MAX_MESSAGE_BYTES = NoticeRequests.MAX_MESSAGE_BYTES

        /** A notification's texts are sensitive. */
        const val SENSITIVE = true

        /** A runtime permission from API 33. */
        private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
        private const val RUNTIME_PERMISSION_API = 33

        /** The message is the exception's class name, or "detached" before `onAttach`. */
        private const val ERROR_FAILED = -1
    }
}
