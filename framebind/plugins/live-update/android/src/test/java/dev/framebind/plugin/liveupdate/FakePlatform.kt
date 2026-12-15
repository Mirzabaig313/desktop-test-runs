package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost

/** [Notifications] on a map: what a phone holds, and what the plugin asked of it. */
internal class FakeNotifications : Notifications {
    var enabled = true
    var canPromote = true
    var channelOff = false

    /** The notifications held now, by id, with the plan each was posted from. */
    val held = LinkedHashMap<Int, NotificationPlan>()

    /** Ids whose posted copy carries `FLAG_PROMOTED_ONGOING`. */
    val promoted = HashSet<Int>()

    /** Every plan posted, in order, with its id. */
    val posts = ArrayList<Pair<Int, NotificationPlan>>()

    /** Every `ensureChannel`, in order; a null name is the app's label. */
    val channelCalls = ArrayList<String?>()

    /** Every `cancel`, in order. */
    val cancelled = ArrayList<Int>()

    var cancelAllCalls = 0

    /** How many times the plugin read the held notifications. */
    var activeCalls = 0

    /** Run inside `post`, before the notification lands: a detach that overlaps a show, say. */
    var duringPost: () -> Unit = {}

    /** Thrown by `post` when set. */
    var postFailure: RuntimeException? = null

    override fun areEnabled() = enabled

    override fun canPostPromoted() = canPromote

    override fun ensureChannel(name: String?) {
        channelCalls += name
    }

    override fun channelIsOff() = channelOff

    override fun active(): List<ActiveLive> {
        activeCalls++
        return held.keys.map { ActiveLive(it, it in promoted) }
    }

    override fun post(id: Int, plan: NotificationPlan) {
        postFailure?.let { throw it }
        duringPost()
        held[id] = plan
        posts += id to plan
    }

    override fun cancel(id: Int) {
        cancelled += id
        held.remove(id)
        promoted.remove(id)
    }

    override fun cancelAll() {
        cancelAllCalls++
        held.clear()
        promoted.clear()
    }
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
internal class Rig(platformLevel: Int = 36, scheduleLimit: Int = 1_024) {
    val notifications = FakeNotifications()
    val settings = FakeSettingsPage()
    val mainThread = FakeMainThread()
    val host = TestPluginHost(sensitive = true, scheduleLimit = scheduleLimit)
    val plugin = LiveUpdatePlugin {
        LivePlatform(notifications, settings, mainThread, platformLevel)
    }

    /** Each call's answer, by call id, in order. */
    val answers = ArrayList<Pair<Long, PluginAnswer>>()

    private var nextId = 1L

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
