package dev.framebind.host.plugin

/**
 * For tests: Android's notification service for one tag, with its client side, as removals depend
 * on it.
 *
 * - Posts and cancels are carried out in order, [lagMs] after the call. [advance] moves the time.
 * - With [isThrottled] a [Manager] drops repeated cancels and updates past 5 a second, as Android
 *   16 QPR2 does.
 * - A snoozed notification is off the screen but listed. When it is cancelled it stays listed until
 *   the snooze ends.
 * - [app] holds what Android counts for a whole app. Several services can share it.
 *
 * Thread-safe. The `binder` of a call runs with no lock held.
 */
class FakeNotificationService<T : Any>(
    val isThrottled: Boolean = true,
    var lagMs: Long = 0,
    val app: FakeNotifyingApp = FakeNotifyingApp(),
) {
    private class Snoozed<T>(val value: T, var isCancelled: Boolean = false)

    private val shown = LinkedHashMap<Int, T>()
    private val snoozed = LinkedHashMap<Int, Snoozed<T>>()

    init {
        app.serve { shown.size }
    }

    val onScreen: Map<Int, T> get() = synchronized(app) { LinkedHashMap(shown) }

    /** Snoozed and not cancelled. */
    val asleep: Set<Int>
        get() = synchronized(app) { snoozed.filterValues { !it.isCancelled }.keys.toSet() }

    /** What `getActiveNotifications` answers. */
    val listed: Set<Int> get() = synchronized(app) { shown.keys + snoozed.keys }

    /** Shows [value], as an earlier run of the app left it. */
    fun seed(id: Int, value: T) = synchronized(app) { shown[id] = value }

    /** Moves the time and does what is due. */
    fun advance(ms: Long) = app.advance(ms)

    /** The user snoozes [id], if it is on the screen. */
    fun snooze(id: Int) {
        synchronized(app) { shown.remove(id)?.let { snoozed[id] = Snoozed(it) } }
    }

    /** The snooze of [id] ends. */
    fun wake(id: Int) {
        synchronized(app) {
            val was = snoozed.remove(id) ?: return
            if (!was.isCancelled) shown[id] = was.value
        }
    }

    private fun show(id: Int, value: T) {
        snoozed.remove(id)
        shown[id] = value
    }

    /** One `NotificationManager`. */
    inner class Manager {
        private val known = HashMap<Int, Boolean>()
        private val updates = FakeRate(CLIENT_ALPHA)
        private val cancels = FakeRate(CLIENT_ALPHA)

        /** [binder] runs in place of the call to the service and can throw. */
        fun notify(id: Int, value: T, binder: () -> Unit = {}) {
            if (!passes(id, isPost = true, updates)) return
            binder()
            synchronized(app) {
                if (!app.takes(isUpdate = id in shown)) return
                app.order(lagMs) {
                    app.carriedOut()
                    // A new one under a snoozed id stays off the screen too.
                    val isAsleep = snoozed[id]?.isCancelled == false
                    if (isAsleep) snoozed[id] = Snoozed(value) else show(id, value)
                }
            }
        }

        /** [binder] as for [notify]. */
        fun cancel(id: Int, binder: () -> Unit = {}) {
            if (!passes(id, isPost = false, cancels)) return
            binder()
            synchronized(app) {
                app.order(lagMs) {
                    shown.remove(id)
                    snoozed[id]?.isCancelled = true
                }
            }
        }

        /** Notes the call before the service gets it, as Android's client does. False drops it. */
        private fun passes(id: Int, isPost: Boolean, rate: FakeRate): Boolean =
            synchronized(app) {
                if (!isThrottled) return true
                if (known[id] == isPost) {
                    if (rate.at(app.nowMs) > FakeRate.MAX) return false
                    rate.update(app.nowMs)
                }
                known[id] = isPost
                true
            }
    }

    private companion object {
        const val CLIENT_ALPHA = 0.7
    }
}

/**
 * For tests: what Android counts for one app over all tags, and the time. It silently drops an
 * update past 5 posts a second. New posts count too, but are dropped only when the app shows
 * [maxShown].
 *
 * [countsWhenPosted] plays Android 11 to 14, which count a post only once it is on the screen and
 * give the past more weight.
 */
class FakeNotifyingApp(
    private val countsWhenPosted: Boolean = false,
    private val maxShown: Int = 50,
) {
    private class Step(val dueMs: Long, val run: () -> Unit)

    private val rate = FakeRate(if (countsWhenPosted) 0.8 else 0.7)
    private val steps = ArrayList<Step>()
    private val shown = ArrayList<() -> Int>()

    /** How many posts the service dropped. */
    var shed = 0
        private set

    /** The time since the phone started. */
    @Volatile var nowMs = 1_000_000L
        private set

    /** Whether the service has room for one more. */
    fun hasRoom(): Boolean = synchronized(this) { shown.sumOf { it() } < maxShown }

    /** Moves the time and does what is due, in order. */
    fun advance(ms: Long) = synchronized(this) {
        nowMs += ms
        runDue()
    }

    internal fun serve(shownNow: () -> Int) = synchronized(this) { shown += shownNow }

    internal fun order(lagMs: Long, run: () -> Unit) {
        steps += Step(nowMs + lagMs, run)
        runDue()
    }

    /** Whether the service takes a post, which it then counts. */
    internal fun takes(isUpdate: Boolean): Boolean {
        val isTaken = if (isUpdate) rate.at(nowMs) <= FakeRate.MAX else hasRoom()
        if (!isTaken) shed++ else if (!countsWhenPosted) rate.update(nowMs)
        return isTaken
    }

    internal fun carriedOut() {
        if (countsWhenPosted) rate.update(nowMs)
    }

    private fun runDue() {
        while (true) {
            val due = steps.firstOrNull { it.dueMs <= nowMs } ?: return
            steps -= due
            due.run()
        }
    }
}

/** Android's `RateEstimator`. [alpha] is the weight of the past. */
internal class FakeRate(private val alpha: Double) {
    private var lastMs: Long? = null
    private var gapS = 1_000.0

    fun at(nowMs: Long): Double = if (lastMs == null) 0.0 else 1 / gap(nowMs)

    fun update(nowMs: Long) {
        if (lastMs != null) gapS = gap(nowMs)
        lastMs = nowMs
    }

    private fun gap(nowMs: Long): Double {
        val sinceS = maxOf((nowMs - checkNotNull(lastMs)) / 1_000.0, 0.0005)
        return alpha * gapS + (1 - alpha) * sinceS
    }

    companion object {
        /** The most updates a second. */
        const val MAX = 5.0
    }
}
