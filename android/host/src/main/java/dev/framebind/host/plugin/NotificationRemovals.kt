package dev.framebind.host.plugin

/**
 * Posts and removes a plugin's notifications, for a plugin that promises that nothing stays on the
 * screen after a removal. One for the process and its tag. It keeps ids only, never a text.
 *
 * - A removal is noted with [owe] before it is tried, and counts as made once Android's `cancel`
 *   returned. One that fails stays owed for [settle], [cancelOwed] and [RemovalRetry]. Android's
 *   list of notifications is not proof: it can still hold one that the user snoozed, and lack one
 *   just posted.
 * - Only one thread at a time works on an id, so a late removal never takes a newer notification
 *   away. Another waits up to [turnWaitMs]. No lock is held during a call to Android.
 * - Posts go through the app's one [gate], which spaces them. Removals do not wait there.
 *
 * Android handles a post and a later cancel of the same id in that order. Not checked for services
 * that phone makers changed.
 */
class NotificationRemovals(
    private val notifications: OwnNotifications,
    private val turnWaitMs: Long = MAX_TURN_WAIT_MS,
    private val gate: PostGate = PostGate.process,
) {
    private val turns = Turns()
    private val debts = RemovalDebts()

    /** Given to the gate and not made yet. Guarded by itself. */
    private val underWay = ArrayList<Post>()

    /** For tests. Each one keeps texts of its plugin alive. */
    internal val postsUnderWay: Int get() = synchronized(underWay) { underWay.size }

    /** Any thread. Whether any removal is owed. */
    fun isOwed(): Boolean = debts.isOwed()

    /** Any thread. */
    fun owes(id: Int): Boolean = debts.of(id) != null

    /** Any thread. The ids that owe a removal. */
    fun owed(): List<Int> = debts.ids()

    /** Any thread. How many removals were ever owed. */
    fun noted(): Long = debts.noted()

    /**
     * Any thread. Notes that the notifications [ids] have to go, and drops their posts that still
     * wait at the gate.
     */
    fun owe(ids: List<Int>) {
        // The posts first: one that has not seen this has not read the new debt either.
        synchronized(underWay) { for (post in underWay) if (post.id in ids) post.isDropped = true }
        debts.owe(ids)
    }

    /**
     * Not on the main thread. Runs [work] while no other thread works on [id].
     *
     * @throws IllegalStateException when another thread still does after [turnWaitMs].
     */
    fun <T> inTurn(id: Int, work: () -> T): T {
        check(turns.take(id, turnWaitMs)) { TURN_TAKEN }
        try {
            return work()
        } finally {
            turns.give(id)
        }
    }

    /** False, without running [work], when another thread works on [id]. */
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
     * Not on the main thread. Runs [post] once the gate lets it through, now or later on the gate's
     * thread. [post] gets the time it waited and returns whether it posted. It is left out when
     * [id] was removed meanwhile, or when [isOver] says that nobody waits for it any more.
     *
     * With [replaces] the new notification takes the place of the old one, whose removal is then no
     * longer owed. When [isOver] is true right after the post, the removal of the new one is owed
     * at once.
     *
     * [ended] runs once on the same thread, with what [post] threw or null.
     *
     * @throws IllegalStateException when too many posts wait. [ended] does not run then.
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

        /** Only while this thread has the turn of [id]. */
        private fun postNow(waitedMs: Long): Boolean {
            // Read before isDropped, as [owe] writes them in the other order.
            val replaced = debts.of(id)
            if (isMoot() || !work(waitedMs)) return false
            if (replaces) debts.pay(id, replaced)
            if (isOver()) debts.owe(listOf(id))
            return true
        }

        override fun ended() = whenEnded(failure)
    }

    /**
     * Not on the main thread. Makes the removals that [ids] owe. [beforeEach] runs before each
     * cancel and [atTheEnd] once at the end. The first failure is thrown after that, and what
     * failed stays owed.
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

    /** One that was shown again since owes nothing and stays. */
    private fun cancelOwedOf(id: Int, cancel: () -> Unit) {
        val debt = debts.of(id) ?: return
        cancel()
        debts.pay(id, debt)
    }

    /**
     * Any thread, also the main one. Cancels everything that is owed without waiting for another
     * thread. An id that another thread works on is cancelled too but stays owed, since that thread
     * may be posting. The first failure is thrown at the end.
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
        /** How long a call waits for another thread's work on an id before it fails. */
        const val MAX_TURN_WAIT_MS = 2_000L

        private const val TURN_TAKEN = "another call is at work on this notification"
    }
}
