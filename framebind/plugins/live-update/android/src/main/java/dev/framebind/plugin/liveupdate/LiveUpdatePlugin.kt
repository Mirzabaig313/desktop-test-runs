package dev.framebind.plugin.liveupdate

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.DelayedReply
import dev.framebind.host.plugin.NoRoomException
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
 * Rust sends the next show only when the answer arrives. Android's limit of 5 updates a second is
 * the app's, for everything it posts, so each post also goes through the app's one
 * [dev.framebind.host.plugin.PostGate]: it can wait there, up to 1.5 s, on the thread
 * `framebind-notification-post`, and holds up no other call.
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
     * One that ends stays here until its `cancel` returned, so that a `cancel` that throws or
     * hangs leaves it for the next `end_all` and for [onDetach].
     */
    private val known = HashMap<Long, Boolean>()

    /** Those of [known] whose end came and did not hold at once. Guarded by [lock]. */
    private val ended = HashSet<Long>()

    /** Main thread. Removes any notification a former process or an ended activity left. */
    override fun onAttach(host: PluginHost) {
        detached = false
        val platform = makePlatform(host)
        session = Session(host, platform)
        // This activity's live updates are numbered from the start again.
        synchronized(lock) {
            known.clear()
            ended.clear()
        }
        platform.removals.removeLeftovers()
    }

    /**
     * Main thread. Cancels every live update this plugin posted: no Rust is left to update it. An
     * end that waited in the bridge's queue and never ran is made by this too. It waits for no
     * call: one that still hangs in a `cancel` has forgotten none of its ids.
     */
    override fun onDetach() {
        detached = true
        val removals = session?.platform?.removals ?: return
        removals.removeAtDetach(knownIds().map { it.toInt() }, this)
    }

    private fun knownIds(): List<Long> = synchronized(lock) { known.keys.toList() }

    /**
     * `plugin-bg`, with no lock held. Takes [ids] off the screen, and forgets each once its
     * `cancel` returned. The first failure is thrown at the end.
     */
    private fun removeAndForget(removals: LiveRemovals, ids: List<Long>) {
        synchronized(lock) { ended += ids }
        try {
            removals.remove(ids.map { it.toInt() }, this)
        } finally {
            val gone = ids.filterNot { removals.owes(it.toInt()) }
            synchronized(lock) { forget(gone) }
        }
    }

    /** Under [lock]. */
    private fun forget(ids: List<Long>) {
        known.keys.removeAll(ids.toSet())
        ended.removeAll(ids.toSet())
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
     * `plugin-bg`. Posts now, or when the app's gate lets it through; this returns before a post
     * that waits, so an end that comes next overtakes it. The answer is sent
     * [LiveContentModel.MIN_UPDATE_INTERVAL_MS] after the post.
     */
    private fun show(call: PluginCall, current: Session) {
        val request = decoding(call, LiveContentModel::readShow)
        val platform = current.platform
        platform.notifications.ensureChannel(null)
        if (!admit(request.id, platform)) return call.badMessage()
        var reply: ByteArray? = null
        platform.removals.post(request.id.toInt(), this, { detached }, { waitedMs ->
            val (outcome, isPromoted) = post(request, platform, waitedMs)
            reply = LiveWire.showReply(outcome, promotion(platform, isPromoted))
            outcome == LiveWire.OUTCOME_SHOWN
        }) { failure ->
            if (failure != null) {
                call.error(ERROR_FAILED, failure.javaClass.simpleName)
            } else {
                // With none an end came before the post, and Rust has closed the live update.
                val said = reply ?: LiveWire.showReply(
                    LiveWire.OUTCOME_REMOVED, promotion(platform, false),
                )
                DelayedReply.replyAfterInterval(
                    call, current.host, LiveContentModel.MIN_UPDATE_INTERVAL_MS, said,
                )
            }
        }
    }

    /**
     * Any thread. Admits a show of [id]: one already in play, or a new one while fewer than
     * [LiveContentModel.MAX_LIVE_UPDATES] are. The wire has one message for a start and an
     * update, so a show of an id the plugin never saw is a start.
     *
     * Rust gives up on an `end` after `MAX_BUSY_RETRIES`, and then the id would stay here for
     * good. When the set is full, the ids that were posted and that Android no longer lists (the
     * notification timed out, or the user dismissed it) are dropped before the new id is
     * counted. An id with no posted notification is kept: the list says nothing about it.
     */
    private fun admit(id: Long, platform: LivePlatform): Boolean {
        val isFull = synchronized(lock) {
            id !in known && known.size >= LiveContentModel.MAX_LIVE_UPDATES
        }
        val held = if (isFull) platform.notifications.active() else emptyList()
        return admit(id, held, platform.removals)
    }

    private fun admit(
        id: Long,
        held: List<ActiveLive>,
        removals: LiveRemovals,
    ): Boolean = synchronized(lock) {
        when {
            detached -> false
            id in known -> {
                // Shown after an end that failed: in play again, so [dropGone] has to keep it.
                ended.remove(id)
                true
            }
            else -> {
                if (known.size >= LiveContentModel.MAX_LIVE_UPDATES) dropGone(held, removals)
                if (known.size >= LiveContentModel.MAX_LIVE_UPDATES) {
                    false
                } else {
                    known[id] = false
                    true
                }
            }
        }
    }

    /**
     * Under [lock]: forgets the posted ids that Android no longer holds, and the ended ones whose
     * removal the retry has made.
     */
    private fun dropGone(held: List<ActiveLive>, removals: LiveRemovals) {
        val heldIds = held.mapTo(HashSet()) { it.id }
        val gone = known.filter { (id, posted) ->
            (posted && id.toInt() !in heldIds) || (id in ended && !removals.owes(id.toInt()))
        }
        forget(gone.keys.toList())
    }

    /**
     * In the turn of the id, [waitedMs] after the show came. Decides the outcome from what Android
     * holds now, and posts; returns it with whether the copy before was promoted. A notification of
     * an id posted before that is gone is not posted again: the user dismissed it or its timeout
     * passed.
     * @throws NoRoomException when Android has no room for a new one.
     */
    private fun post(
        request: ShowRequest,
        platform: LivePlatform,
        waitedMs: Long,
    ): Pair<Int, Boolean> {
        val notifications = platform.notifications
        val id = request.id.toInt()
        val previous = notifications.active().firstOrNull { it.id == id }
        val outcome = when {
            wasPosted(request.id) && previous == null -> LiveWire.OUTCOME_REMOVED
            !notifications.areEnabled() -> refused(request.id, LiveWire.OUTCOME_NOTIFICATIONS_OFF)
            notifications.channelIsOff() -> refused(request.id, LiveWire.OUTCOME_CHANNEL_OFF)
            else -> {
                if (previous == null && !notifications.hasRoomFor(id)) throw NoRoomException()
                val level = platform.platformLevel
                notifications.post(id, NotificationPlan.of(request.content, level, waitedMs))
                markPosted(request.id)
                LiveWire.OUTCOME_SHOWN
            }
        }
        return outcome to (previous?.promoted == true)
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

    /** `plugin-bg`. The end of an id the plugin does not know succeeds with an empty reply. */
    private fun end(call: PluginCall, platform: LivePlatform) {
        val id = decoding(call, LiveContentModel::readEnd)
        val isKnown = synchronized(lock) { id in known }
        if (isKnown) removeAndForget(platform.removals, listOf(id))
        call.reply()
    }

    /** `plugin-bg`. Cancels every live update in play. */
    private fun endAll(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        removeAndForget(platform.removals, knownIds())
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

        /** The Rust `Channel::secret`: a live update's texts are sensitive. */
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
