package dev.framebind.host.plugin

/**
 * The posts and the removals of a plugin's notifications, for a plugin that promises that nothing
 * stays on the screen after a removal.
 *
 * - **A removal is owed** ([owe]) before it is tried, and paid once its `cancel` returned. The
 *   system's list is not asked: it can hold a cancelled one that the user snoozed, and miss a post
 *   that the service has not reached.
 * - **One that throws or hangs stops no other.** What failed stays owed, for the next [settle],
 *   for [cancelOwed] and for [RemovalRetry].
 * - **An id is one thread's at a time,** so no late removal takes a newer notification away and no
 *   old text lands on a newer one. Another thread waits for at most [turnWaitMs]. No lock is held
 *   over a call to Android.
 *
 * **Every post goes through the app's one [gate]** ([post]), which spaces them. A removal waits for
 * no post there: what an [owe] finds waiting is not posted any more.
 *
 * Android carries out a post and a later cancel of one id in that order: its service does both on
 * one handler (`NotificationManagerService.java:11156`, android-16.0.0_r1). So one cancel that
 * reached it is enough. A phone maker's own service was not read.
 *
 * One for the process and the tag, since the notifications are the process's. Ids only, never a
 * text.
 */
class NotificationRemovals(
    private val notifications: OwnNotifications,
    private val turnWaitMs: Long = MAX_TURN_WAIT_MS,
    private val gate: PostGate = PostGate.process,
) {
    private val turns = Turns()
    private val debts = RemovalDebts()

    /** The posts that were given to the gate and are not made. Guarded by itself. */
    private val underWay = ArrayList<Post>()

    /** How many there are: each keeps the texts of its plugin alive. */
    internal val postsUnderWay: Int get() = synchronized(underWay) { underWay.size }

    /** Any thread. Whether a removal is not made. */
    fun isOwed(): Boolean = debts.isOwed()

    /** Any thread. Whether [id] owes one. */
    fun owes(id: Int): Boolean = debts.of(id) != null

    /** Any thread. The ids that owe one. */
    fun owed(): List<Int> = debts.ids()

    /** Any thread. How many removals were ever owed, for [RemovalRetry]. */
    fun noted(): Long = debts.noted()

    /**
     * Any thread. Notes that what [ids] have on screen has to go, and what waits for them at the
     * gate is dropped. A post that is being made is taken away by the removal.
     */
    fun owe(ids: List<Int>) {
        // The drop is first: a post that did not see it has not read the new debt either.
        synchronized(underWay) { for (post in underWay) if (post.id in ids) post.isDropped = true }
        debts.owe(ids)
    }

    /**
     * Not on the main thread. Runs [work] in the turn of [id].
     * @throws IllegalStateException when another thread still has it after [turnWaitMs].
     */
    fun <T> inTurn(id: Int, work: () -> T): T {
        check(turns.take(id, turnWaitMs)) { TURN_TAKEN }
        try {
            return work()
        } finally {
            turns.give(id)
        }
    }

    /** Runs [work] in the turn of [id]; false, and nothing ran, when it is taken. */
    private fun tryInTurn(id: Int, work: () -> Unit): Boolean {
        if (!turns.take(id)) return false
        try {
            work()
        } finally {
            turns.give(id)
        }
        return true
    }

    /**
     * Not on the main thread. Has [post] run in the turn of [id] once the gate lets a post through:
     * now, or later on the gate's thread. [post] is given how long it waited in ms, and returns
     * whether it posted. It does not run at all when an [owe] of the id came meanwhile, or when
     * [isOver] says that nobody is left to be told, and no turn is held over the wait.
     *
     * With [replaces] the new one takes the place of what the id has: that needs no removal any
     * more, so none that is made later takes this one away. A removal that came to be owed during
     * the post stays owed. When [isOver] is true after it, the removal of the new one is owed; that
     * is noted in the turn, so what somebody else shows after it is left alone.
     *
     * [ended] runs once, after the turn and on the same thread, with what [post] threw or what the
     * turn's wait did, or with null.
     * @throws IllegalStateException when too many posts wait; [ended] does not run then.
     */
    fun post(
        id: Int,
        isOver: () -> Boolean = { false },
        replaces: Boolean = true,
        post: (waitedMs: Long) -> Boolean,
        ended: (failure: RuntimeException?) -> Unit,
    ) {
        val new = Post(id, isOver, replaces, post, ended)
        synchronized(underWay) { underWay += new }
        var isTaken = false
        try {
            gate.enter(new)
            isTaken = true
        } finally {
            if (!isTaken) synchronized(underWay) { underWay -= new }
        }
    }

    /** A post on its way: ids and what the plugin gave, no text of its own. */
    private inner class Post(
        val id: Int,
        private val isOver: () -> Boolean,
        private val replaces: Boolean,
        private val work: (Long) -> Boolean,
        private val whenEnded: (RuntimeException?) -> Unit,
    ) : GatedPost {
        @Volatile var isDropped = false
        private var failure: RuntimeException? = null

        override fun isMoot() = isDropped || isOver()

        override fun post(waitedMs: Long): Boolean = try {
            inTurn(id) { postNow(waitedMs) }
        } catch (e: RuntimeException) {
            failure = e
            true
        } finally {
            synchronized(underWay) { underWay -= this }
        }

        /** In the turn of [id]. */
        private fun postNow(waitedMs: Long): Boolean {
            // Read before the look at isDropped ([owe]).
            val replaced = debts.of(id)
            if (isMoot() || !work(waitedMs)) return false
            if (replaces) debts.pay(id, replaced)
            if (isOver()) debts.owe(listOf(id))
            return true
        }

        override fun ended() = whenEnded(failure)
    }

    /**
     * Not on the main thread. Makes the removals that [ids] owe. An id that another thread is at
     * work on comes last. [beforeEach] runs in the turn of each id, before its cancel, and
     * [atTheEnd] once after all. The first failure is thrown at the end; what failed stays owed.
     */
    fun settle(ids: List<Int>, beforeEach: (Int) -> Unit = {}, atTheEnd: () -> Unit = {}) {
        val failures = FirstFailure()
        val cancel by lazy(LazyThreadSafetyMode.NONE) { notifications.canceller() }
        val remove = { id: Int ->
            tryInTurn(id) {
                failures.during { beforeEach(id) }
                failures.during { cancelOwedOf(id) { cancel(id) } }
            }
        }
        val busy = ids.filterNot(remove)
        if (busy.isNotEmpty()) {
            turns.await(busy, turnWaitMs)
            val left = busy.filterNot(remove)
            failures.during { check(left.isEmpty()) { TURN_TAKEN } }
        }
        failures.during(atTheEnd)
        failures.rethrow()
    }

    /** In the turn of [id]. One that was shown again since owes nothing and is left alone. */
    private fun cancelOwedOf(id: Int, cancel: () -> Unit) {
        val debt = debts.of(id) ?: return
        cancel()
        debts.pay(id, debt)
    }

    /**
     * Any thread, the main one too. Has Android cancel once more everything that is owed, and waits
     * for no thread. One that another thread is at work on is cancelled all the same and stays
     * owed, since that thread may be in a post. The first failure is thrown at the end.
     */
    fun cancelOwed() {
        val failures = FirstFailure()
        val cancel by lazy(LazyThreadSafetyMode.NONE) { notifications.canceller() }
        for (id in owed()) {
            failures.during {
                val isMade = tryInTurn(id) { cancelOwedOf(id) { cancel(id) } }
                if (!isMade && owes(id)) cancel(id)
            }
        }
        failures.rethrow()
    }

    companion object {
        /** The longest a call waits for another thread's work on an id. Past it the call fails. */
        const val MAX_TURN_WAIT_MS = 2_000L

        private const val TURN_TAKEN = "another call is at work on this notification"
    }
}
