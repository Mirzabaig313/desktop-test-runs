package dev.framebind.plugin.notifications

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.DelayedReply
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The notifications plugin's Kotlin half, on channel `framebind.notifications`; its Rust half is
 * the `framebind-plugin-notifications` crate (`plugins/notifications/rust`), which documents the
 * calls, and `plugins/notifications/wire-vectors.txt` holds every half to one contract. An app
 * lists `NotificationsPlugin()` in its `HostActivity`'s `plugins`.
 *
 * **Privacy.** Every text is shown outside the app and read by apps with notification access, so
 * the plugin never logs one and keeps none in a field. A payload is zero-filled right after it is
 * read; the `String`s made of it cannot be wiped, and live until the call that posts them returns.
 * A secure locked screen shows nothing of a notification unless the app says otherwise. With
 * several of them Android can show a summary of its own there: the app's name and icon, no text.
 *
 * **A scheduled notification's texts** wait in the memory of Android's system process, in the
 * intent of its alarm. No other app is given them before it is posted; the system itself, and
 * whoever has root, can read them. A restart of the phone and a force stop of the app drop the
 * alarm with its texts, and nothing shows. On the disk the plugin keeps the id and a number of each
 * schedule, no text and no time ([ScheduleMarks]).
 *
 * **After a `clear`** none of the 24 notifications stays, on screen or scheduled, from this run or
 * an earlier one ([Notices]). A `clear` or a `remove` that fails is answered as failed and made
 * again while the process lives; one that still waited for its turn as the activity ended is made
 * then. Android can freeze a process with nothing on screen, and the tries then stand still.
 * Notifications outlive the app: attaching removes nothing, and detaching only what a `clear` or a
 * `remove` still owes. An app whose activity runs in a process of its own (`android:process`) is
 * not supported: the receiver and the marks are the main process's.
 *
 * **Threads.** Calls run on this plugin's one `plugin-bg` thread, one at a time in the order they
 * came. A post that Android would drop now waits, up to 1.5 s, on the thread
 * `framebind-notification-post` ([dev.framebind.host.plugin.PostGate]), and holds up no other call.
 * A show is answered [NoticeRequests.MIN_SHOW_INTERVAL_MS] after its post, from `plugin-control`;
 * the Rust half sends the next one then. `onAttach`, `onDetach`, the answer of
 * the permission dialog and the settings page run on the main thread.
 */
class NotificationsPlugin internal constructor(
    private val makePlatform: (PluginHost) -> NoticePlatform,
) : Plugin {
    /** The plugin on the phone's own notifications. */
    constructor() : this({ host -> androidPlatform(host) })

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** One attach: the host, the phone, and whether the activity has ended. */
    private class Session(val host: PluginHost, val platform: NoticePlatform) {
        val notices = platform.notices

        /** Set before anything is cancelled, so that a post which overlaps the end goes again. */
        @Volatile var isOver = false

        /** One object, since [PendingTap.unlisten] knows it by identity. */
        val onTap: (Tap) -> Boolean = { host.emit(NoticeWire.TAPPED, NoticeWire.tapped(it)) }
    }

    @Volatile private var session: Session? = null

    /** Main thread. */
    override fun onAttach(host: PluginHost) {
        session = Session(host, makePlatform(host))
    }

    /**
     * Main thread. A `clear` or a `remove` that no thread took is owed all the same, and [onDetach]
     * makes it. Anything else is dropped.
     */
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

    /**
     * Main thread. Removes only what a `clear` or a `remove` still owes, and waits for no call: one
     * that hangs has forgotten none of its ids.
     */
    override fun onDetach() {
        val current = session ?: return
        current.isOver = true
        current.platform.taps.unlisten(current.onTap)
        current.notices.cancelOwed()
    }

    /** `plugin-control`. The tap that started the app is given now. */
    override fun onListen() {
        session?.let { it.platform.taps.listen(it.onTap) }
    }

    /** `plugin-control`. A tap waits for the next listener again. */
    override fun onUnlisten() {
        session?.let { it.platform.taps.unlisten(it.onTap) }
    }

    /**
     * `plugin-bg`. A message that does not decode or breaks a rule is a bad message. Any other
     * failure is thrown, and the bridge answers it with the exception's class name only.
     */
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
     * Reads the payload with [read] and zero-fills it, whether or not it read. The bridge wipes it
     * only when the call is answered, which for a show is more than a second after its post.
     */
    private fun <T> reading(call: PluginCall, read: (ByteArray) -> T): T =
        try {
            read(call.payload)
        } finally {
            call.payload.fill(0)
        }

    /**
     * Returns before the post when that has to wait, so a `clear` that comes next overtakes it.
     * Answered from the thread that posts.
     */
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

    /** One that was refused is answered at once: it took nothing of the system's limit. */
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

    /**
     * The answer comes from the main thread. Below API 33 there is no permission to ask for and no
     * dialog, so it is the present state.
     */
    private fun requestAccess(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        if (current.platform.level < RUNTIME_PERMISSION_API) {
            return call.reply(accessReply(current, PermissionState.GRANTED))
        }
        current.host.requestPermissionState(POST_NOTIFICATIONS) { state ->
            call.reply(accessReply(current, state))
        }
    }

    /** With the permission and the app's notifications turned off only the settings help. */
    private fun accessReply(current: Session, permission: Int): ByteArray {
        val isOff = permission == PermissionState.GRANTED && !current.notices.areEnabled()
        return NoticeWire.accessReply(if (isOff) PermissionState.BLOCKED else permission)
    }

    private fun openSettings(call: PluginCall, current: Session) {
        reading(call, NoticeRequests::readEmpty)
        current.platform.mainThread.post { openSettingsPage(call, current) }
    }

    /** Main thread. True when `startActivity` returned, false when no activity shows the page. */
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
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = NoticeWire.CHANNEL

        /** The Rust `Channel::max_message`: [NoticeRequests.MAX_MESSAGE_BYTES]. */
        const val MAX_MESSAGE_BYTES = NoticeRequests.MAX_MESSAGE_BYTES

        /** The Rust `Channel::secret`: a notification's texts are sensitive. */
        const val SENSITIVE = true

        /** `Manifest.permission.POST_NOTIFICATIONS`, a runtime permission from API 33. */
        private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
        private const val RUNTIME_PERMISSION_API = 33

        /**
         * The plugin error of a failure that is not a bad message. Its message is the exception's
         * class name, or "detached" for a call that reached the plugin before `onAttach`.
         */
        private const val ERROR_FAILED = -1
    }
}
