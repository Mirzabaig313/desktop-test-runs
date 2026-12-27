package dev.framebind.plugin.notifications

import android.content.SharedPreferences
import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.RemovalRetry
import dev.framebind.host.plugin.TestGate
import dev.framebind.host.plugin.TestPluginHost
import dev.framebind.host.plugin.TestRetryTimer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue

/** A hang guard only. */
internal const val GUARD_S = 10L

/** An alarm that the phone holds. */
internal class FakeAlarm(val mark: Long, val afterMs: Long, val message: ByteArray)

/**
 * The phone: its notifications, alarms and disk. It outlives a [Rig], as the real one outlives the
 * app's process. [log] has every call that changes something, in order. Any thread.
 */
internal class FakePhone(
    /** Android's service, with its lag and the client's throttle. */
    val service: FakeNotificationService<PostPlan> = FakeNotificationService(),
) : Poster {
    var enabled = true
    val offChannels = HashSet<String>()

    /** The application's manager, which every post goes through. */
    private val manager = service.Manager()
    private val alarms = LinkedHashMap<Int, FakeAlarm>()
    private val changes = ArrayList<String>()

    /** The disk's file of the marks. */
    val disk = FakeDisk()

    /** Run inside each call, with no lock held, before the call has its effect. */
    @Volatile var duringPost: (Int) -> Unit = {}
    @Volatile var duringCancel: (Int) -> Unit = {}
    @Volatile var duringAlarmCancel: (Int) -> Unit = {}
    @Volatile var duringAlarmSet: (Int) -> Unit = {}

    /** Run once an alarm is set, before the call returns. */
    @Volatile var afterAlarmSet: (Int) -> Unit = {}

    /** The array that the last alarm was set with, not a copy. */
    var alarmsMessage: ByteArray? = null

    val log: List<String> get() = synchronized(this) { changes.toList() }

    fun clearLog() = synchronized(this) { changes.clear() }

    fun ids(): Set<Int> = service.onScreen.keys

    fun plan(id: Int): PostPlan = service.onScreen.getValue(id)

    fun alarmIds(): Set<Int> = synchronized(this) { alarms.keys.toSet() }

    fun alarm(id: Int): FakeAlarm = synchronized(this) { alarms.getValue(id) }

    /** What an earlier run left on screen. */
    fun seed(vararg ids: Int) {
        for (id in ids) service.seed(id, PostPlan.of(notice("From before")))
    }

    /** The alarm is due: the system takes it out and has it in hand. */
    fun due(id: Int): FakeAlarm = synchronized(this) { alarms.remove(id)!! }

    override fun areEnabled() = enabled

    override fun ensureChannel(plan: PostPlan) = note("channel ${plan.channelId}")

    override fun channelIsOff(channelId: String) = channelId in offChannels

    override fun post(id: Int, plan: PostPlan) = manager.notify(id, plan) {
        duringPost(id)
        note("post $id")
    }

    override fun canceller(): (Int) -> Unit {
        val fresh = service.Manager()
        return { id ->
            fresh.cancel(id) {
                duringCancel(id)
                note("cancel $id")
            }
            // As TaggedNotifications does, for the posting manager's memory.
            manager.cancel(id)
        }
    }

    override fun held(): Set<Int> = service.listed

    override fun hasRoomFor(id: Int) = id in service.listed || service.app.hasRoom()

    fun setAlarm(id: Int, mark: Long, afterMs: Long, message: ByteArray) {
        duringAlarmSet(id)
        alarmsMessage = message
        synchronized(this) { alarms[id] = FakeAlarm(mark, afterMs, message.copyOf()) }
        note("alarm $id")
        afterAlarmSet(id)
    }

    fun cancelAlarm(id: Int) {
        duringAlarmCancel(id)
        synchronized(this) { alarms.remove(id) }
        note("cancel alarm $id")
    }

    private fun note(change: String) {
        synchronized(this) { changes += change }
    }
}

/** The phone's alarms, as the half calls them. */
internal class FakeAlarms(private val phone: FakePhone) : Alarms {
    override fun set(id: Int, mark: Long, afterMs: Long, message: ByteArray) =
        phone.setAlarm(id, mark, afterMs, message)

    override fun cancel(id: Int) = phone.cancelAlarm(id)
}

/** What is left of the app's preferences file when its process ends. */
internal class FakeDisk {
    @Volatile var stored: Map<String, Long> = emptyMap()
    @Volatile var isFull = false

    /** Every read throws, as a file that cannot be opened. */
    @Volatile var isBroken = false
}

/**
 * One process's `SharedPreferences` over [disk], with the three things the marks need of it: an
 * `apply` holds in memory at once and is on the disk only after a `commit`, a `commit` with
 * nothing in it writes what an `apply` left, and one that cannot write says so.
 */
internal class FakePreferences(private val disk: FakeDisk) : SharedPreferences {
    private val memory = HashMap(disk.stored)

    override fun getLong(key: String, defValue: Long): Long =
        synchronized(this) { memory[key] ?: defValue }

    override fun contains(key: String): Boolean {
        check(!disk.isBroken) { "no file" }
        return synchronized(this) { key in memory }
    }

    override fun edit(): SharedPreferences.Editor = Edit()

    private inner class Edit : SharedPreferences.Editor {
        private val changes = LinkedHashMap<String, Long?>()

        override fun putLong(key: String, value: Long) = changing { changes[key] = value }

        override fun remove(key: String) = changing { changes[key] = null }

        override fun apply() {
            synchronized(this@FakePreferences) {
                for ((key, value) in changes) {
                    if (value == null) memory.remove(key) else memory[key] = value
                }
            }
        }

        override fun commit(): Boolean {
            apply()
            if (disk.isFull) return false
            disk.stored = synchronized(this@FakePreferences) { HashMap(memory) }
            return true
        }

        private inline fun changing(change: () -> Unit): SharedPreferences.Editor {
            change()
            return this
        }

        override fun putString(key: String, value: String?) = unused()
        override fun putStringSet(key: String, values: MutableSet<String>?) = unused()
        override fun putInt(key: String, value: Int) = unused()
        override fun putFloat(key: String, value: Float) = unused()
        override fun putBoolean(key: String, value: Boolean) = unused()
        override fun clear() = unused()
    }

    override fun getAll(): MutableMap<String, *> = HashMap(memory)
    override fun getString(key: String, defValue: String?) = unused()
    override fun getStringSet(key: String, defValues: MutableSet<String>?) = unused()
    override fun getInt(key: String, defValue: Int) = unused()
    override fun getFloat(key: String, defValue: Float) = unused()
    override fun getBoolean(key: String, defValue: Boolean) = unused()

    override fun registerOnSharedPreferenceChangeListener(
        listener: SharedPreferences.OnSharedPreferenceChangeListener?,
    ) = unused()

    override fun unregisterOnSharedPreferenceChangeListener(
        listener: SharedPreferences.OnSharedPreferenceChangeListener?,
    ) = unused()

    private fun unused(): Nothing = throw UnsupportedOperationException("the marks are longs")
}

/** Stops the first caller of [pass] until [letGo], as a call to Android that hangs. */
internal class Hang {
    private val hangs = CountDownLatch(1)
    private val released = CountDownLatch(1)
    @Volatile private var isUsed = false

    /** The first call hangs; the ones after it pass. */
    fun pass() {
        synchronized(this) {
            if (isUsed) return
            isUsed = true
        }
        hangs.countDown()
        assertTrue("let go", released.await(GUARD_S, TimeUnit.SECONDS))
    }

    fun await() = assertTrue("it hangs", hangs.await(GUARD_S, TimeUnit.SECONDS))

    fun letGo() = released.countDown()
}

/**
 * The app's process on [phone]: a plugin with a [TestPluginHost], and the answers its calls gave.
 * Another [Rig] on the same phone is a later run of the app; [again] is a later activity of the
 * same process.
 */
internal class Rig(
    val phone: FakePhone = FakePhone(),
    private val level: Int = 36,
    turnWaitMs: Long = 0,
    private val shared: Rig? = null,
    isGateInline: Boolean = true,
) {
    /** The process's one gate. What waits there is posted at once, on the phone's time. */
    val gate: TestGate = shared?.gate ?: TestGate(phone.service.app, isGateInline)

    /** The retry's time. */
    val timer: TestRetryTimer = shared?.timer ?: TestRetryTimer()

    val removals: NotificationRemovals =
        shared?.removals ?: NotificationRemovals(phone, turnWaitMs, gate.gate)

    val notices: Notices = shared?.notices ?: Notices(
        poster = phone,
        alarms = FakeAlarms(phone),
        marks = ScheduleMarks { FakePreferences(phone.disk) },
        removals = removals,
        retry = {
            RemovalRetry("removal", it::isOwed, it::noted, it::settleOwed, timer) { work -> work() }
        },
    )
    val taps: PendingTap = shared?.taps ?: PendingTap()
    val host = TestPluginHost()
    val mainThread = ArrayList<Runnable>()
    var settings: () -> Unit = {}

    val plugin = NotificationsPlugin {
        NoticePlatform(notices, taps, { settings() }, { mainThread += it }, level)
    }

    /** Each call's answer, by call id, in order. */
    private val answers = ArrayList<Pair<Long, PluginAnswer>>()
    private var lastId = 0L

    fun attach(): Rig = apply { plugin.onAttach(host) }

    /** A later activity of the same process, attached. */
    fun again(): Rig = Rig(phone, level, shared = this).attach()

    /** Builds a call and runs its `onCall` on this thread, as the bridge does. */
    fun call(method: Int, payload: ByteArray = ByteArray(0)): PluginCall {
        val call = synchronized(answers) {
            val id = ++lastId
            PluginTesting.forTest(plugin, id, method, payload) {
                synchronized(answers) { answers += id to it }
            }
        }
        PluginTesting.runOnCall(plugin, call)
        return call
    }

    fun show(id: Int, notice: Notice = notice()) =
        call(NoticeWire.SHOW, RequestWriter.show(id.toLong(), notice))

    fun schedule(id: Int, notice: Notice = notice(), afterMs: Long = 60_000) =
        call(NoticeWire.SCHEDULE, RequestWriter.schedule(id.toLong(), afterMs, notice))

    fun remove(id: Int) = call(NoticeWire.REMOVE, RequestWriter.remove(id.toLong()))

    fun clear() = call(NoticeWire.CLEAR)

    /** The activity ends while a call of [method] waits for a thread. */
    fun unrun(method: Int, payload: ByteArray = ByteArray(0)) {
        val call = PluginTesting.forTest(plugin, 0, method, payload) { error("answered") }
        PluginTesting.unrunForTest(plugin, call)
    }

    /** What [ScheduledReceiver] does with [alarm]. */
    fun fire(alarm: FakeAlarm, ended: () -> Unit = {}) =
        notices.alarmFired(alarm.mark, alarm.message.copyOf(), ended)

    fun answersOf(id: Long): List<PluginAnswer> =
        synchronized(answers) { answers.filter { it.first == id }.map { it.second } }

    /** The bytes of the call's one answer, which must be a reply. */
    fun replyOf(call: PluginCall): List<Int> =
        (answersOf(call.id).single() as PluginAnswer.Reply).payload.map { it.toInt() }

    fun assertFailed(call: PluginCall, exception: String) {
        val failed = listOf<PluginAnswer>(PluginAnswer.Error(-1, exception))
        assertEquals(failed, answersOf(call.id))
    }

    fun assertEmptyReply(call: PluginCall) = assertEquals(emptyList<Int>(), replyOf(call))
}
