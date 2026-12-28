package dev.framebind.plugin.liveupdate

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.DelayedReply
import dev.framebind.host.plugin.NoRoomException
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The Live Updates plugin's Kotlin half, channel `framebind.live_update`. The Rust crate
 * `framebind-plugin-live-update` documents the methods and the wire.
 *
 * Posting is a binder call, so calls run one at a time on a background thread. A show is answered
 * [LiveContentModel.MIN_UPDATE_INTERVAL_MS] after its post, and Rust waits for that before the
 * next. Android's update rate limit counts everything the app posts, so posts also pass the app's
 * [dev.framebind.host.plugin.PostGate] and may wait up to 1.5 s.
 *
 * Privacy: the texts are shown outside the app and read by apps with notification access. The
 * plugin logs none and keeps none in a field. A show's payload is zero-filled once decoded; the
 * `String`s cannot be wiped. The lock screen shows nothing unless the content says otherwise.
 */
class LiveUpdatePlugin internal constructor(
    private val makePlatform: (PluginHost) -> LivePlatform,
) : Plugin {
    constructor() : this({ host -> androidPlatform(host) })

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private class Session(val host: PluginHost, val platform: LivePlatform)

    @Volatile private var session: Session? = null

    @Volatile private var detached = false

    private val lock = Any()

    /**
     * The ids in play, each with whether Android was given a notification of it. An ended id stays
     * until its `cancel` returned, so that a failed or hung one is tried again. Guarded by [lock].
     */
    private val known = HashMap<Long, Boolean>()

    /** Ended, but not yet removed. Guarded by [lock]. */
    private val ended = HashSet<Long>()

    /** Removes what a former process or activity left. */
    override fun onAttach(host: PluginHost) {
        detached = false
        val platform = makePlatform(host)
        session = Session(host, platform)
        // A new activity numbers its live updates from the start.
        synchronized(lock) {
            known.clear()
            ended.clear()
        }
        platform.removals.removeLeftovers()
    }

    /**
     * Cancels everything this plugin posted, as no Rust is left to update it. Waits for no call.
     */
    override fun onDetach() {
        detached = true
        val removals = session?.platform?.removals ?: return
        removals.removeAtDetach(knownIds().map { it.toInt() }, this)
    }

    private fun knownIds(): List<Long> = synchronized(lock) { known.keys.toList() }

    /** Forgets an id only once its `cancel` returned. */
    private fun removeAndForget(removals: LiveRemovals, ids: List<Long>) {
        synchronized(lock) { ended += ids }
        try {
            removals.remove(ids.map { it.toInt() }, this)
        } finally {
            val gone = ids.filterNot { removals.owes(it.toInt()) }
            synchronized(lock) { forget(gone) }
        }
    }

    private fun forget(ids: List<Long>) {
        known.keys.removeAll(ids.toSet())
        ended.removeAll(ids.toSet())
    }

    /** A plugin error carries the exception's class name only. */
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
     * Zero-fills the payload at once. The bridge would do it only at the answer, which for a show
     * is a second later.
     */
    private fun <T> decoding(call: PluginCall, read: (ByteArray) -> T): T =
        try {
            read(call.payload)
        } finally {
            call.payload.fill(0)
        }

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

    /** Below API 33 there is nothing to request. */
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

    /** False when no activity shows the page, and below API 36, which has none. */
    private fun openPromotionSettings(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        if (platform.platformLevel < NotificationPlan.PROMOTION_API) {
            return call.reply(LiveWire.openedReply(false))
        }
        platform.mainThread.post { openSettingsPage(call, platform) }
    }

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

    private fun setChannelName(call: PluginCall, platform: LivePlatform) {
        val name = decoding(call, LiveContentModel::readChannelName)
        platform.notifications.ensureChannel(name)
        call.reply()
    }

    /** Returns without waiting for a gated post, so that a following end can overtake it. */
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
                // Ended before the post.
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
     * A show of an unknown id starts a live update. An id whose `end` Rust gave up on would stay
     * forever, so when the set is full, posted ids Android no longer lists are dropped. Unposted
     * ones are kept, as the list says nothing about them.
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
                // In play again.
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

    private fun dropGone(held: List<ActiveLive>, removals: LiveRemovals) {
        val heldIds = held.mapTo(HashSet()) { it.id }
        val gone = known.filter { (id, posted) ->
            (posted && id.toInt() !in heldIds) || (id in ended && !removals.owes(id.toInt()))
        }
        forget(gone.keys.toList())
    }

    /**
     * A posted notification that is gone is not posted again: the user dismissed it or it timed
     * out. @throws NoRoomException when Android has no room.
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
     * A refused first show frees the id, as Rust sends no `end` for it. A refused later one keeps
     * it: the earlier copy is still posted.
     */
    private fun refused(id: Long, outcome: Int): Int {
        synchronized(lock) { if (known[id] == false) known.remove(id) }
        return outcome
    }

    private fun markPosted(id: Long) = synchronized(lock) {
        if (id in known) known[id] = true
    }

    private fun promotion(platform: LivePlatform, previousCopyPromoted: Boolean): Int = when {
        previousCopyPromoted -> LiveWire.PROMOTION_PROMOTED
        platform.platformLevel < NotificationPlan.PROMOTION_API -> LiveWire.PROMOTION_UNSUPPORTED
        !platform.notifications.canPostPromoted() -> LiveWire.PROMOTION_NOT_ALLOWED
        else -> LiveWire.PROMOTION_REQUESTED
    }

    /** Ending an unknown id succeeds. */
    private fun end(call: PluginCall, platform: LivePlatform) {
        val id = decoding(call, LiveContentModel::readEnd)
        val isKnown = synchronized(lock) { id in known }
        if (isKnown) removeAndForget(platform.removals, listOf(id))
        call.reply()
    }

    private fun endAll(call: PluginCall, platform: LivePlatform) {
        decoding(call, LiveContentModel::readEmpty)
        removeAndForget(platform.removals, knownIds())
        call.reply()
    }

    companion object {
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = LiveWire.CHANNEL

        const val MAX_MESSAGE_BYTES = LiveContentModel.MAX_MESSAGE_BYTES

        /** A live update's texts are sensitive. */
        const val SENSITIVE = true

        /** A runtime permission from API 33. */
        private const val POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
        private const val RUNTIME_PERMISSION_API = 33

        /** The message is the exception's class name, or "detached" before `onAttach`. */
        private const val ERROR_FAILED = -1
    }
}
