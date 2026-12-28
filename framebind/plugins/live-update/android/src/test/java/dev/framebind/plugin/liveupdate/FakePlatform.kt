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

internal class FakeNotifications(
    /** Android's service, with its delay and the client's throttle. */
    val service: FakeNotificationService<NotificationPlan> = FakeNotificationService(),
) : Notifications {
    private val manager = service.Manager()

    var enabled = true
    var canPromote = true
    var channelOff = false

    val held: Map<Int, NotificationPlan> get() = service.onScreen

    fun seed(id: Int, plan: NotificationPlan) = service.seed(id, plan)

    fun dismiss(id: Int) = service.Manager().cancel(id)

    val promoted = HashSet<Int>()

    val posts = ArrayList<Pair<Int, NotificationPlan>>()

    val channelCalls = ArrayList<String?>()

    val cancelled = ArrayList<Int>()

    var activeCalls = 0

    var duringPost: () -> Unit = {}

    var postFailure: RuntimeException? = null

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
            manager.cancel(id)
            promoted.remove(id)
        }
    }

    override fun held(): Set<Int> = service.listed

    override fun hasRoomFor(id: Int) = id in service.listed || service.app.hasRoom()
}

internal class FakeSettingsPage : SettingsPage {
    var action: () -> Unit = {}
    var opens = 0

    override fun open() {
        opens++
        action()
    }
}

internal class FakeMainThread : MainThread {
    private val waiting = ArrayList<Runnable>()

    val pending: Int get() = waiting.size

    override fun post(block: Runnable) {
        waiting += block
    }

    fun runAll() {
        val due = ArrayList(waiting)
        waiting.clear()
        due.forEach { it.run() }
    }
}

internal class Rig(
    private val platformLevel: Int = 36,
    scheduleLimit: Int = 1_024,
    val notifications: FakeNotifications = FakeNotifications(),
    turnWaitMs: Long = 0,
    shared: Rig? = null,
    isGateInline: Boolean = true,
) {
    /** A waiting post runs at once on the fake clock. */
    val gate: TestGate = shared?.gate ?: TestGate(notifications.service.app, isGateInline)
    val settings = FakeSettingsPage()
    val mainThread = FakeMainThread()
    val host = TestPluginHost(scheduleLimit = scheduleLimit)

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

    val answers = ArrayList<Pair<Long, PluginAnswer>>()

    private var nextId = 1L

    fun again(): Rig = Rig(platformLevel, notifications = notifications, shared = this).attach()

    fun attach(): Rig {
        plugin.onAttach(host)
        return this
    }

    fun call(method: Int, payload: ByteArray = ByteArray(0)): PluginCall {
        val id = nextId++
        val call = PluginTesting.forTest(plugin, id, method, payload) { answers += id to it }
        PluginTesting.runOnCall(plugin, call)
        return call
    }

    fun answersOf(id: Long): List<PluginAnswer> =
        answers.filter { it.first == id }.map { it.second }

    fun onlyAnswer(): PluginAnswer = answers.single().second

    fun replyBytes(id: Long): ByteArray =
        (answersOf(id).single() as PluginAnswer.Reply).payload
}
