package dev.framebind.host.plugin

/**
 * Tests only (`:host`'s test fixtures; never in the app): Android's notification service for one
 * tag and its client side, as android-16.0.0_r4 has them, for what a removal depends on.
 *
 * - The service carries out posts and cancels in the order they came, [lagMs] after each, on its
 *   handler. Time is the test's ([advance]).
 * - A [Manager] keeps its own memory of what it posted and cancelled, and with [isThrottled] drops
 *   a repeated cancel, and a repeated post, past 5 a second (`NotificationManager.discardCancel`,
 *   `discardNotify`, `RateEstimator`).
 * - A snoozed notification is off the screen and in the list. One that is cancelled meanwhile stays
 *   in the list until the snooze ends, and does not come back then.
 * - What counts for the whole app, its rate and its most notifications, is [app]'s, which several
 *   services can share.
 *
 * Thread-safe: a call's own work, its binder part, runs with no lock held.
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

    /** What is on the screen now. */
    val onScreen: Map<Int, T> get() = synchronized(app) { LinkedHashMap(shown) }

    /** What the user snoozed and nobody cancelled. */
    val asleep: Set<Int>
        get() = synchronized(app) { snoozed.filterValues { !it.isCancelled }.keys.toSet() }

    /** What `getActiveNotifications` answers. */
    val listed: Set<Int> get() = synchronized(app) { shown.keys + snoozed.keys }

    /** Puts [value] on the screen, as an earlier run of the app left it. */
    fun seed(id: Int, value: T) = synchronized(app) { shown[id] = value }

    /** Time passes, and the handler does what is due. */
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

        /** Posts [value]; [binder] runs where the call to the service is, and can throw. */
        fun notify(id: Int, value: T, binder: () -> Unit = {}) {
            if (!passes(id, isPost = true, updates)) return
            binder()
            synchronized(app) {
                if (!app.takes(isUpdate = id in shown)) return
                app.order(lagMs) {
                    app.carriedOut()
                    // A new one of an id that is snoozed stays off the screen with it.
                    val isAsleep = snoozed[id]?.isCancelled == false
                    if (isAsleep) snoozed[id] = Snoozed(value) else show(id, value)
                }
            }
        }

        /** Cancels; [binder] as for [notify]. */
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

        /** Notes the call before the service is asked, as the client does; false drops it. */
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
 * Tests only: what Android's notification service counts for one whole app, over every tag, and the
 * time. An update past 5 a second is dropped without a word, and a new one is not, but counts
 * towards the rate. A new one is dropped too when the app has [maxShown] on the screen.
 *
 * [countsWhenPosted] is Android 11 to 14: the estimate is heavier with the past, and a post counts
 * only once it is on the screen (`NotificationManagerService.checkDisqualifyingFeatures`,
 * `NotificationUsageStats`). Later ones count it as it is accepted.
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

    /** Time passes, and the service does what is due, in the order it came. */
    fun advance(ms: Long) = synchronized(this) {
        nowMs += ms
        runDue()
    }

    internal fun serve(shownNow: () -> Int) = synchronized(this) { shown += shownNow }

    internal fun order(lagMs: Long, run: () -> Unit) {
        steps += Step(nowMs + lagMs, run)
        runDue()
    }

    /** Whether the service takes a post, with what it notes of one. */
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

/** `RateEstimator`: the past counts [alpha] of the new estimate. */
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
