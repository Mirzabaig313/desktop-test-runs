package dev.framebind.plugin.notifications

import android.app.Notification
import android.app.NotificationManager
import android.os.Build
import android.os.SystemClock
import dev.framebind.host.plugin.PostGate
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import kotlin.random.Random

/** The rows about what is on screen: each returns the numbers it read. */
internal class ShowLab(private val phone: LabPhone) {
    private val everyId = 0 until NoticeRequests.MAX_NOTIFICATIONS

    /** Show, replace, remove and clear, and what the system's list says after each. */
    fun show(): String {
        val first = phone.send(LabMessages.show(0, LabNotice("One")), waitMs = LabPhone.ANSWER_MS)
        check(first.single() == LabPhone.SHOWN) { "a show said ${first.single()}" }
        phone.show(1, LabNotice("Two", text = "More"))
        phone.awaitIds(0, 1)
        phone.show(0, LabNotice("Three"))
        check(LabPhone.waitFor(REPLACED_MS) { phone.held(0)?.title() == "Three" }) {
            "the first one was not replaced"
        }
        phone.awaitIds(0, 1)
        phone.make(LabMessages.remove(0))
        phone.awaitIds(1)
        for (id in everyId) phone.show(id, LabNotice("Number $id"))
        phone.awaitIds(*everyId.toList().toIntArray())
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "shown=${everyId.count()}"
    }

    /** The importance and the lock screen's part of each mode, read back from the system. */
    fun look(): String {
        phone.show(0, LabNotice(TITLE, TEXT))
        phone.show(1, LabNotice(TITLE, TEXT, "quiet", "Quiet", 0, lock = 1, publicTitle = PUBLIC))
        phone.show(2, LabNotice(TITLE, TEXT, "loud", "Loud", 2, lock = 1))
        phone.show(3, LabNotice(TITLE, TEXT, "loud", "Loud", 2, lock = 2))
        phone.shown(phone.send(LabMessages.liveShow(LIVE_ID, TITLE)).single())
        phone.awaitIds(0, 1, 2, 3)
        looks(0, "default", NotificationManager.IMPORTANCE_DEFAULT, Notification.VISIBILITY_SECRET)
        looks(1, "quiet", NotificationManager.IMPORTANCE_LOW, Notification.VISIBILITY_PRIVATE)
        looks(2, "loud", NotificationManager.IMPORTANCE_HIGH, Notification.VISIBILITY_PRIVATE)
        looks(3, "loud", NotificationManager.IMPORTANCE_HIGH, Notification.VISIBILITY_PUBLIC)
        val live = phone.held().firstOrNull { it.tag == LabPhone.LIVE_TAG }?.notification
            ?: throw LabFailure("the live update is not there")
        check(live.visibility == Notification.VISIBILITY_SECRET && live.publicVersion == null) {
            "the live update has visibility ${live.visibility}"
        }
        phone.make(LabMessages.liveEndAll())
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "modes=4"
    }

    private fun looks(id: Int, channel: String, importance: Int, visibility: Int) {
        val notification = phone.awaitHeld(id).notification
        val channelId = PostPlan.CHANNEL_PREFIX + channel
        check(notification.channelId == channelId) { "$id is on another channel" }
        val made = phone.manager.getNotificationChannel(channelId)?.importance
        check(made == importance) { "$id has importance $made in place of $importance" }
        check(notification.visibility == visibility) {
            "$id has visibility ${notification.visibility} in place of $visibility"
        }
        val flags = Notification.FLAG_LOCAL_ONLY or Notification.FLAG_AUTO_CANCEL
        check(notification.flags and flags == flags) { "$id has flags ${notification.flags}" }
        check(notification.title() == TITLE) { "$id has another title" }
        val public = notification.publicVersion
        // Only the second one names a public title.
        check((public != null) == (id == 1)) { "$id: another public version" }
        if (public == null) return
        check(public.title() == PUBLIC) { "$id: the public version has another title" }
        val texts = public.extras.keySet().mapNotNull {
            @Suppress("DEPRECATION") // Any type is looked at.
            (public.extras.get(it) as? CharSequence)?.toString()
        }
        check(texts.none { it.contains(TITLE) || it.contains(TEXT) }) {
            "$id: the public version has the text"
        }
    }

    /**
     * One that the user snoozed: a `clear` succeeds, and it does not come back at the snooze's
     * end. The first one, with no `clear`, shows that a snooze does end here.
     */
    fun snooze(): String {
        phone.show(5, LabNotice("Back"))
        val back = snoozed(5, SHORT_SNOOZE_MS)
        val start = SystemClock.elapsedRealtime()
        if (!LabPhone.waitFor(SHORT_SNOOZE_MS + SNOOZE_SLACK_MS) { isListed(back) }) {
            throw LabSkip("a snooze does not end on this phone")
        }
        val backMs = SystemClock.elapsedRealtime() - start
        phone.show(6, LabNotice("Short"))
        phone.show(7, LabNotice("Long"))
        val long = snoozed(7, LONG_SNOOZE_MS)
        val short = snoozed(6, SHORT_SNOOZE_MS)
        phone.make(LabMessages.clear())
        SystemClock.sleep(SHORT_SNOOZE_MS + maxOf(backMs - SHORT_SNOOZE_MS, 0) + LabPhone.LATER_MS)
        check(!isListed(short)) { "the short snooze brought it back" }
        phone.shell("cmd notification unsnooze $long")
        SystemClock.sleep(LabPhone.LATER_MS)
        check(!isListed(long)) { "the end of the long snooze brought it back" }
        phone.nothingIsLeft()
        return "back_ms=$backMs"
    }

    /** Snoozes [id] as the user does in the shade; its key. */
    private fun snoozed(id: Int, forMs: Long): String {
        val key = phone.awaitHeld(id).key
        check(LabPhone.waitFor(LISTED_MS) { isListed(key) }) { "$id is not posted" }
        phone.shell("cmd notification snooze --for $forMs $key")
        val isSnoozed = LabPhone.waitFor(LISTED_MS) {
            phone.countLines("cmd notification snoozed") { it.startsWith(key) } > 0
        }
        if (!isSnoozed) throw LabSkip("the phone did not snooze")
        return key
    }

    /** Whether the notification of [key] shows now; a snoozed one does not. */
    private fun isListed(key: String) =
        phone.countLines("cmd notification list") { it.trim() == key } > 0

    /**
     * A show and a `clear` at once, then ten clears in 2 s and a show. The numbers say whether the
     * client's throttle is on: `flag` is 1, 0 or -1 for not known, and the two others count the
     * log's lines about what was dropped, by the client and by the service.
     */
    fun clears(): String {
        for (round in 1..ROUNDS) {
            val id = round % NoticeRequests.MAX_NOTIFICATIONS
            pauseForTheGate(round)
            val answers = phone.send(LabMessages.show(id, LabNotice("Now")), LabMessages.clear())
            phone.shown(answers[0])
            phone.made(answers[1])
            check(LabPhone.waitFor(REPLACED_MS) { phone.held().isEmpty() }) {
                "round $round left ${phone.held().size}"
            }
        }
        val start = SystemClock.elapsedRealtime()
        repeat(CLEARS) {
            phone.make(LabMessages.clear())
            SystemClock.sleep(CLEAR_PAUSE_MS)
        }
        val clearsMs = SystemClock.elapsedRealtime() - start
        phone.show(3, LabNotice("After"))
        phone.awaitIds(3)
        SystemClock.sleep(LabPhone.LATER_MS)
        phone.awaitIds(3)
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        return "rounds=$ROUNDS clears_ms=$clearsMs flag=${throttleFlag()} ${shed()}"
    }

    /**
     * In every third [round] the post goes at once, and in the others it mostly waits at the gate:
     * a `clear` has to overtake both.
     */
    private fun pauseForTheGate(round: Int) {
        if (round % 3 == 1) SystemClock.sleep(PostGate.MIN_GAP_MS)
    }

    private fun throttleFlag(): Int {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return -1
        val line = phone.shellIfThere("aflags list").lineSequence()
            .firstOrNull { THROTTLE in it } ?: return -1
        return when {
            Regex("\\benabled\\b").containsMatchIn(line) -> 1
            Regex("\\bdisabled\\b").containsMatchIn(line) -> 0
            else -> -1
        }
    }

    private fun shed(): String {
        var client = 0
        var service = 0
        phone.countLines(LOG) { line ->
            if ("Shedding" in line && phone.packageName in line) {
                if ("rate limit" in line) client++ else service++
            }
            false
        }
        return "client_shed=$client service_shed=$service"
    }

    /**
     * A post that is under way as the activity ends and starts again, against the `clear` of the
     * new one. What the new one shows after it stays, and nothing older.
     */
    fun late(): String {
        var late = 0
        for (round in 1..ROUNDS) {
            val old = round % NoticeRequests.MAX_NOTIFICATIONS
            val new = (old + 12) % NoticeRequests.MAX_NOTIFICATIONS
            pauseForTheGate(round)
            phone.send(LabMessages.show(old, LabNotice("Old")), waitMs = LabApp.SENT_ONLY)
            pause(Random.nextLong(LATE_MICROS))
            if (phone.restart(isNewFirst = round % 2 == 0)) late++
            phone.made(phone.send(LabMessages.clear(), waitMs = LabPhone.ANSWER_MS).single())
            val isShown = round % 3 != 0
            if (isShown) phone.show(new, LabNotice("New"))
            check(phone.callsHaveEnded()) { "round $round: a call hangs" }
            val wanted = if (isShown) setOf(new) else emptySet()
            check(LabPhone.waitFor(REPLACED_MS) { phone.ids() == wanted }) {
                "round $round: ${phone.ids().size} there in place of ${wanted.size}"
            }
        }
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        if (late == 0) throw LabSkip("no post was under way as the activity ended")
        return "rounds=$ROUNDS late=$late"
    }

    /** Shorter than a sleep can be. */
    private fun pause(micros: Long) {
        val end = SystemClock.elapsedRealtimeNanos() + micros * 1_000
        while (SystemClock.elapsedRealtimeNanos() < end) Thread.yield()
    }

    /**
     * Four live updates that change every second beside a notification that changes too, each paced
     * as its Rust half does. Android drops updates past 5 a second for the app, and the app's gate
     * keeps them under that: a last text that is missing is a failure. The log's lines about what
     * was dropped are counted.
     */
    fun live(): String {
        val pool = Executors.newFixedThreadPool(LIVE_COUNT + 1)
        val work = (1..LIVE_COUNT).map { live ->
            Callable {
                paced(TICKS) { LabMessages.liveShow(LIVE_ID + live, "Live $it") }
            }
        } + Callable {
            paced(NOTICE_TICKS) { LabMessages.show(0, LabNotice("Beside $it")) }
        }
        val refused = try {
            pool.invokeAll(work).sumOf { it.get() }
        } finally {
            pool.shutdown()
        }
        SystemClock.sleep(LIVE_SETTLE_MS)
        val titles = phone.held().map { it.tag to it.title() }
        val last = titles.count { it == LabPhone.LIVE_TAG to "Live $TICKS" }
        val there = titles.count { it.first == LabPhone.LIVE_TAG }
        val beside = titles.count { it == LabPhone.NOTICE_TAG to "Beside $NOTICE_TICKS" }
        for (live in 1..LIVE_COUNT) phone.make(LabMessages.liveEnd(LIVE_ID + live))
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        val said = "there=$there last_texts=$last of $LIVE_COUNT beside_last=$beside " +
            "refused=$refused ${shed()}"
        check(last == LIVE_COUNT && beside == 1 && refused == 0) { said }
        return said
    }

    /** Sends each show when the one before it was answered; how many were not posted. */
    private fun paced(ticks: Int, call: (Int) -> LabCall): Int = (1..ticks).count { tick ->
        val answer = phone.send(call(tick), waitMs = LabPhone.ANSWER_MS).single()
        // A live update's first byte is its outcome, a notification's only byte too.
        !answer.startsWith(LabPhone.SHOWN)
    }

    companion object {
        const val LOG = "logcat -d -b main,system,crash,events"
        private const val THROTTLE = "nm_binder_perf_throttle_notify"
        private const val TITLE = "Long title"
        private const val TEXT = "Whole text"
        private const val PUBLIC = "Short"
        private const val ROUNDS = 100
        private const val CLEARS = 10
        private const val CLEAR_PAUSE_MS = 150L
        private const val REPLACED_MS = 3_000L
        private const val LISTED_MS = 4_000L
        private const val SHORT_SNOOZE_MS = 6_000L
        private const val LONG_SNOOZE_MS = 600_000L
        private const val SNOOZE_SLACK_MS = 10_000L

        /** The longest time from the late post's call to the activity's end, in microseconds. */
        private const val LATE_MICROS = 3_000L
        private const val LIVE_ID = 100
        private const val LIVE_COUNT = 4
        private const val TICKS = 10
        private const val NOTICE_TICKS = 8
        private const val LIVE_SETTLE_MS = 1_500L
    }
}
