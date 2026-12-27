package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.RemovalRetry
import dev.framebind.host.plugin.TestGate
import dev.framebind.host.plugin.TestPluginHost
import dev.framebind.host.plugin.TestRetryTimer

/** [Notifications] on a map: what a phone holds, and what the plugin asked of it. */
internal class FakeNotifications(
    /** Android's service, with its lag and the client's throttle. */
    val service: FakeNotificationService<NotificationPlan> = FakeNotificationService(),
) : Notifications {
    /** The application's manager, which every post goes through. */
    private val manager = service.Manager()

    var enabled = true
    var canPromote = true
    var channelOff = false

    /** The notifications on the screen now, by id, with the plan each was posted from. */
    val held: Map<Int, NotificationPlan> get() = service.onScreen

    /** One that an earlier run left. */
    fun seed(id: Int, plan: NotificationPlan) = service.seed(id, plan)

    /** The user takes [id] away, or its time is over. */
    fun dismiss(id: Int) = service.Manager().cancel(id)

    /** Ids whose posted copy carries `FLAG_PROMOTED_ONGOING`. */
    val promoted = HashSet<Int>()

    /** Every plan posted, in order, with its id. */
    val posts = ArrayList<Pair<Int, NotificationPlan>>()

    /** Every `ensureChannel`, in order; a null name is the app's label. */
    val channelCalls = ArrayList<String?>()

    /** Every `cancel`, in order. */
    val cancelled = ArrayList<Int>()

    /** How many times the plugin read the held notifications. */
    var activeCalls = 0

    /** Run inside `post`, before the notification lands: a detach that overlaps a show, say. */
    var duringPost: () -> Unit = {}

    /** Thrown by `post` when set. */
    var postFailure: RuntimeException? = null

    /** Run inside `cancel` with its id, before the notification goes: a hang, or a throw. */
    var duringCancel: (Int) -> Unit = {}

    override fun areEnabled() = enabled

    override fun canPostPromoted() = canPromote

    override fun ensureChannel(name: String?) {
        channelCalls += name
    }

    override fun channelIsOff() = channelOff

    override fun active(): List<ActiveLive> {
        activeCalls++
        return service.listed.map { ActiveLive(it, it in promoted) }
    }

    override fun post(id: Int, plan: NotificationPlan) {
        postFailure?.let { throw it }
        manager.notify(id, plan) { duringPost() }
        posts += id to plan
    }

    override fun canceller(): (Int) -> Unit {
        val fresh = service.Manager()
        return { id ->
            fresh.cancel(id) {
                duringCancel(id)
                cancelled += id
            }
            // As TaggedNotifications does, for the posting manager's memory.
            manager.cancel(id)
            promoted.remove(id)
        }
    }

    override fun held(): Set<Int> = service.listed

    override fun hasRoomFor(id: Int) = id in service.listed || service.app.hasRoom()
}

/** A [SettingsPage] that runs [action] when opened. */
internal class FakeSettingsPage : SettingsPage {
    var action: () -> Unit = {}
    var opens = 0

    override fun open() {
        opens++
        action()
    }
}

/** A [MainThread] that runs a posted block only when the test says so. */
internal class FakeMainThread : MainThread {
    private val waiting = ArrayList<Runnable>()

    val pending: Int get() = waiting.size

    override fun post(block: Runnable) {
        waiting += block
    }

    /** Runs every block posted so far. */
    fun runAll() {
        val due = ArrayList(waiting)
        waiting.clear()
        due.forEach { it.run() }
    }
}

/** A plugin on fakes, with a [TestPluginHost], and the answers its calls gave. */
internal class Rig(
    private val platformLevel: Int = 36,
    scheduleLimit: Int = 1_024,
    val notifications: FakeNotifications = FakeNotifications(),
    turnWaitMs: Long = 0,
    shared: Rig? = null,
    isGateInline: Boolean = true,
) {
    /** The process's one gate. What waits there is posted at once, on the phone's time. */
    val gate: TestGate = shared?.gate ?: TestGate(notifications.service.app, isGateInline)
    val settings = FakeSettingsPage()
    val mainThread = FakeMainThread()
    val host = TestPluginHost(scheduleLimit = scheduleLimit)

    /** The time of the retry. */
    val timer: TestRetryTimer = shared?.timer ?: TestRetryTimer()
    val removals: LiveRemovals = shared?.removals ?: LiveRemovals(
        NotificationRemovals(notifications, turnWaitMs, gate.gate), notifications,
    ) { owed ->
        val settle = { owed.settle(owed.owed()) }
        RemovalRetry("removal", owed::isOwed, owed::noted, settle, timer) { it() }
    }
    val plugin = LiveUpdatePlugin {
        LivePlatform(notifications, removals, settings, mainThread, platformLevel)
    }

    /** Each call's answer, by call id, in order. */
    val answers = ArrayList<Pair<Long, PluginAnswer>>()

    private var nextId = 1L

    /** A later activity of the same process, attached. */
    fun again(): Rig = Rig(platformLevel, notifications = notifications, shared = this).attach()

    fun attach(): Rig {
        plugin.onAttach(host)
        return this
    }

    /** Builds a call and runs its `onCall` on this thread, as the bridge does. */
    fun call(method: Int, payload: ByteArray = ByteArray(0)): PluginCall {
        val id = nextId++
        val call = PluginTesting.forTest(plugin, id, method, payload) { answers += id to it }
        PluginTesting.runOnCall(plugin, call)
        return call
    }

    /** The answers of the call numbered [id]. */
    fun answersOf(id: Long): List<PluginAnswer> =
        answers.filter { it.first == id }.map { it.second }

    /** The answer of the only call so far; fails when it has none or more than one. */
    fun onlyAnswer(): PluginAnswer = answers.single().second

    /** The bytes of the call's one answer, which must be a reply. */
    fun replyBytes(id: Long): ByteArray =
        (answersOf(id).single() as PluginAnswer.Reply).payload
}
