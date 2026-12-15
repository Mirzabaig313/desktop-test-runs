package dev.framebind.plugin.liveupdate

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The Live Updates plugin's Kotlin half, on channel `framebind.live_update`; its Rust half is the
 * `framebind-plugin-live-update` crate (`plugins/live-update/rust`), which documents the methods
 * and the wire (`plugins/live-update/wire-vectors.txt` holds both halves to one layout). An app
 * lists `LiveUpdatePlugin()` in its `HostActivity`'s `plugins`.
 *
 * Threads: calls run on this plugin's one `plugin-bg` thread, one at a time in arrival order
 * ([runsOnMain] is false and [concurrency] is 1), because posting a notification is a binder call.
 * `onAttach`, `onDetach` and the permission and settings results run on the main thread. A show's
 * answer is sent [LiveContentModel.MIN_UPDATE_INTERVAL_MS] after its post, from `plugin-control`:
 * Rust sends the next show only when the answer arrives, so the system's limit of 5 updates a
 * second for the app holds without a timer on either side.
 *
 * Privacy: every text is shown outside the app (the shade, the chip, the lock screen, an island)
 * and read by apps with notification access, so the plugin never logs one and keeps none in a
 * field. A show's payload is zero-filled right after it is decoded; the decoded `String`s cannot
 * be wiped and live only until the call that posts them returns. The lock screen shows nothing
 * unless the app's content says otherwise.
 */
class LiveUpdatePlugin internal constructor(
    private val makePlatform: (PluginHost) -> LivePlatform,
) : Plugin {
    /** The plugin on the phone's platform notifications. */
    constructor() : this({ host -> androidPlatform(host) })

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** What `onAttach` made: the host and the phone. */
    private class Session(val host: PluginHost, val platform: LivePlatform)

    @Volatile private var session: Session? = null

    /** Set by `onDetach`, before it cancels anything, so a show that overlaps it cleans up. */
    @Volatile private var detached = false

    private val lock = Any()

    /**
     * The ids of the live updates in play, each with whether Android was given a notification of
     * it. At most [LiveContentModel.MAX_LIVE_UPDATES]; ids only, never a text. Guarded by [lock].
     */
    private val known = HashMap<Long, Boolean>()

    /** Main thread. Removes any notification a former process left. */
    override fun onAttach(host: PluginHost) {
        detached = false
        val platform = makePlatform(host)
        session = Session(host, platform)
        platform.notifications.cancelAll()
    }

    /** Main thread. Cancels every live update this plugin posted: no Rust is left to update it. */
    override fun onDetach() {
        detached = true
        val ids = synchronized(lock) { known.keys.toList().also { known.clear() } }
        val notifications = session?.platform?.notifications ?: return
        for (id in ids) notifications.cancel(id.toInt())
    }

    /**
     * `plugin-bg`. A message that does not decode or breaks a rule is a bad message; any other
     * failure is thrown, which the bridge answers as a plugin error with the exception's class
     * name only.
     */
    override fun onCall(call: PluginCall) {
        val current = session ?: return call.error(ERROR_FAILED, "detached")
        try {
            dispatch(call, current)
        } catch (e: DecodeException) {
            call.badMessage()
        } catch (e: ContentRefusal) {
            call.badMessage()
        }
    }

    private fun dispatch(call: PluginCall, current: Session) {
        when (call.method) {
            LiveWire.ACCESS -> access(call, current.platform)
            LiveWire.REQUEST_NOTIFICATIONS -> requestNotifications(call, current)
            LiveWire.OPEN_PROMOTION_SETTINGS -> openPromotionSettings(call, current.platform)
            LiveWire.SET_CHANNEL_NAME -> setChannelName(call, current.platform)
            LiveWire.SHOW -> show(call, current)
            LiveWire.END -> end(call, current.platform)
            LiveWire.END_ALL -> endAll(call, current.platform)
            else -> call.unknownMethod()
        }
    }

    /**
     * Reads the payload with [read] and zero-fills it, whether or not it read. The bridge wipes a
     * background plugin's payload when the call is answered, which for a show is a second after
     * its post, so the plugin does not leave a title and text in the array until then.
     */
    private fun <T> decoding(call: PluginCall, read: (ByteArray) -> T): T =
        try {
            read(call.payload)
        } finally {
            call.payload.fill(0)
        }

    /** `plugin-bg`. Answers at once. */
    private fun access(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        call.reply(accessReply(platform, platform.notifications.areEnabled()))
    }

    private fun accessReply(platform: LivePlatform, notifications: Boolean): ByteArray {
        val promotion = when {
            platform.platformLevel < NotificationPlan.PROMOTION_API ->
                LiveWire.PROMOTION_ACCESS_UNSUPPORTED
            platform.notifications.canPostPromoted() -> LiveWire.PROMOTION_ACCESS_ALLOWED
            else -> LiveWire.PROMOTION_ACCESS_NOT_ALLOWED
        }
        return LiveWire.accessReply(notifications, promotion, platform.platformLevel.toLong())
    }

    /**
     * `plugin-bg`; the answer comes from the main thread.
     * Below API 33 `POST_NOTIFICATIONS` is not a runtime permission, so no request is made and
     * the answer is the current state. The result runs on the main thread, where the answer
     * makes two short binder reads (`areNotificationsEnabled` and, from API 36,
     * `canPostPromotedNotifications`).
     */
    private fun requestNotifications(call: PluginCall, current: Session) {
        decoding(call, LiveContentModel::readEmpty)
        val platform = current.platform
        if (platform.platformLevel < RUNTIME_PERMISSION_API) {
            return call.reply(accessReply(platform, platform.notifications.areEnabled()))
        }
        current.host.requestPermission(POST_NOTIFICATIONS) { granted ->
            call.reply(accessReply(platform, granted && platform.notifications.areEnabled()))
        }
    }

    /**
     * `plugin-bg`; the page is started on the main thread, in a `try`: true when `startActivity`
     * returns, false when no activity shows it. Below API 36 there is no such page and nothing is
     * started.
     */
    private fun openPromotionSettings(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        if (platform.platformLevel < NotificationPlan.PROMOTION_API) {
            return call.reply(LiveWire.openedReply(false))
        }
        platform.mainThread.post { openSettingsPage(call, platform) }
    }

    /** Main thread. */
    private fun openSettingsPage(call: PluginCall, platform: LivePlatform) {
        if (detached) return
        try {
            platform.settings.open()
            call.reply(LiveWire.openedReply(true))
        } catch (e: ActivityNotFoundException) {
            call.reply(LiveWire.openedReply(false))
        } catch (e: RuntimeException) {
            call.error(ERROR_FAILED, e.javaClass.simpleName)
        }
    }

    /** `plugin-bg`. The name goes to Android in this call; the plugin keeps none. */
    private fun setChannelName(call: PluginCall, platform: LivePlatform) {
        val name = decoding(call, LiveContentModel::readChannelName)
        platform.notifications.ensureChannel(name)
        call.reply()
    }

    /**
     * `plugin-bg`. Posts now and answers [LiveContentModel.MIN_UPDATE_INTERVAL_MS] later. The one
     * read of what Android holds serves the admission and the outcome.
     */
    private fun show(call: PluginCall, current: Session) {
        val request = decoding(call, LiveContentModel::readShow)
        val notifications = current.platform.notifications
        notifications.ensureChannel(null)
        val held = notifications.active()
        if (!admit(request.id, held)) return call.badMessage()
        replyAfterInterval(call, current.host, post(request, current.platform, held))
    }

    /**
     * Any thread. Admits a show of [id]: one already in play, or a new one while fewer than
     * [LiveContentModel.MAX_LIVE_UPDATES] are. The wire has one message for a start and an
     * update, so a show of an id the plugin never saw is a start.
     *
     * Rust gives up on an `end` after `MAX_BUSY_RETRIES`, and then the id would stay here for
     * good. When the set is full, the ids that were posted and that [held] no longer lists (the
     * notification timed out, or the user dismissed it) are dropped before the new id is
     * counted. An id with no posted notification is kept: [held] says nothing about it.
     */
    private fun admit(id: Long, held: List<ActiveLive>): Boolean = synchronized(lock) {
        when {
            detached -> false
            id in known -> true
            else -> {
                if (known.size >= LiveContentModel.MAX_LIVE_UPDATES) dropGone(held)
                if (known.size >= LiveContentModel.MAX_LIVE_UPDATES) {
                    false
                } else {
                    known[id] = false
                    true
                }
            }
        }
    }

    /** Under [lock]: forgets the posted ids that Android no longer holds. */
    private fun dropGone(held: List<ActiveLive>) {
        val heldIds = held.mapTo(HashSet()) { it.id }
        known.entries.removeAll { (id, posted) -> posted && id.toInt() !in heldIds }
    }

    /**
     * `plugin-bg`. Decides the outcome from [held], what Android holds, posts, and returns the
     * answer's bytes. A notification of an id posted before that is gone is not posted again:
     * the user dismissed it or its timeout passed.
     */
    private fun post(
        request: ShowRequest,
        platform: LivePlatform,
        held: List<ActiveLive>,
    ): ByteArray {
        val notifications = platform.notifications
        val id = request.id.toInt()
        val previous = held.firstOrNull { it.id == id }
        val outcome = when {
            wasPosted(request.id) && previous == null -> LiveWire.OUTCOME_REMOVED
            !notifications.areEnabled() -> refused(request.id, LiveWire.OUTCOME_NOTIFICATIONS_OFF)
            notifications.channelIsOff() -> refused(request.id, LiveWire.OUTCOME_CHANNEL_OFF)
            else -> {
                notifications.post(id, NotificationPlan.of(request.content, platform.platformLevel))
                markPosted(request.id)
                // A detach that ran during the post has cancelled before this notification landed.
                if (detached) notifications.cancel(id)
                LiveWire.OUTCOME_SHOWN
            }
        }
        return LiveWire.showReply(outcome, promotion(platform, previous?.promoted == true))
    }

    private fun wasPosted(id: Long): Boolean = synchronized(lock) { known[id] == true }

    /**
     * A refusal of an id that was never posted: Rust closes that live update and sends no `end`
     * for it (nothing was shown), so the id is freed here. A refusal of a later show keeps the id:
     * its first copy is still posted and the `end` cancels it.
     */
    private fun refused(id: Long, outcome: Int): Int {
        synchronized(lock) { if (known[id] == false) known.remove(id) }
        return outcome
    }

    private fun markPosted(id: Long) = synchronized(lock) {
        if (id in known) known[id] = true
    }

    /** What Android reports: the previous copy's flag, else the API level and the user's choice. */
    private fun promotion(platform: LivePlatform, previousCopyPromoted: Boolean): Int = when {
        previousCopyPromoted -> LiveWire.PROMOTION_PROMOTED
        platform.platformLevel < NotificationPlan.PROMOTION_API -> LiveWire.PROMOTION_UNSUPPORTED
        !platform.notifications.canPostPromoted() -> LiveWire.PROMOTION_NOT_ALLOWED
        else -> LiveWire.PROMOTION_REQUESTED
    }

    /**
     * `plugin-bg`. Sends [reply] after the update interval, from `plugin-control`, in a block
     * that only replies. It replies at once when `schedule` throws (it does so only with 1,024
     * blocks of this plugin waiting, which at most [LiveContentModel.MAX_LIVE_UPDATES] cannot
     * reach); after the activity is destroyed `schedule` returns a cancelled future and the
     * answer is moot.
     */
    private fun replyAfterInterval(call: PluginCall, host: PluginHost, reply: ByteArray) {
        var scheduled = false
        try {
            host.schedule(LiveContentModel.MIN_UPDATE_INTERVAL_MS) { call.reply(reply) }
            scheduled = true
        } finally {
            if (!scheduled) call.reply(reply)
        }
    }

    /** `plugin-bg`. The end of an id the plugin does not know succeeds with an empty reply. */
    private fun end(call: PluginCall, platform: LivePlatform) {
        val id = decoding(call, LiveContentModel::readEnd)
        val wasKnown = synchronized(lock) { known.remove(id) != null }
        if (wasKnown) platform.notifications.cancel(id.toInt())
        call.reply()
    }

    /** `plugin-bg`. Cancels every live update in play. */
    private fun endAll(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        val ids = synchronized(lock) { known.keys.toList().also { known.clear() } }
        for (id in ids) platform.notifications.cancel(id.toInt())
        call.reply()
    }

    companion object {
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = LiveWire.CHANNEL

        /** The Rust `Channel::max_message`: [LiveContentModel.MAX_MESSAGE_BYTES]. */
        const val MAX_MESSAGE_BYTES = LiveContentModel.MAX_MESSAGE_BYTES

        /** The Rust `Channel::sensitive`: a live update's texts are sensitive. */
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
