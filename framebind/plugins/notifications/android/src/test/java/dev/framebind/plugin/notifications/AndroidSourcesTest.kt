package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MainSources
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

/**
 * Reads the Android code and the manifest, which the JVM tests cannot run, for what a mistake would
 * give away: who can reach the receiver and the activity, what an intent can be changed into, and
 * what the notification is built with. The build file declares `src/main` as an input of the test
 * task, so an edit of these files runs the tests again.
 */
class AndroidSourcesTest {
    private fun code(name: String): String = MainSources.stripComments(
        File("src/main/java/dev/framebind/plugin/notifications/$name").readText(),
    )

    private fun String.count(part: String) = split(part).size - 1

    private val everything =
        MainSources.files().joinToString("\n") { MainSources.stripComments(it.readText()) }

    private fun component(tag: String): Element {
        val factory = DocumentBuilderFactory.newInstance()
        val document = factory.newDocumentBuilder().parse(File("src/main/AndroidManifest.xml"))
        val found = document.getElementsByTagName(tag)
        assertEquals(tag, 1, found.length)
        return found.item(0) as Element
    }

    private fun Element.assertClosed(className: String) {
        assertEquals(
            "dev.framebind.plugin.notifications.$className", getAttribute("android:name"),
        )
        assertEquals("false", getAttribute("android:exported"))
        assertEquals("no intent filter", 0, getElementsByTagName("*").length)
        assertFalse(hasAttribute("android:process"))
    }

    @Test
    fun theReceiverIsNotExported() = component("receiver").assertClosed("ScheduledReceiver")

    @Test
    fun theTapActivityIsNotExported() {
        val activity = component("activity")
        activity.assertClosed("NotificationTapActivity")
        assertEquals("true", activity.getAttribute("android:noHistory"))
        assertEquals("true", activity.getAttribute("android:excludeFromRecents"))
        assertTrue(activity.hasAttribute("android:taskAffinity"))
        assertEquals("", activity.getAttribute("android:taskAffinity"))
        val theme = "@android:style/Theme.NoDisplay"
        assertEquals(theme, activity.getAttribute("android:theme"))
    }

    @Test
    fun oneComponentOfEachKindAndOnePermission() {
        val application = component("application")
        assertEquals(2, application.getElementsByTagName("*").length)
        val permission = component("uses-permission").getAttribute("android:name")
        assertEquals("android.permission.POST_NOTIFICATIONS", permission)
    }

    @Test
    fun everyIntentIsImmutableAndExplicit() {
        assertEquals(3, everything.count("PendingIntent.get"))
        assertEquals(3, everything.count("PendingIntent.FLAG_IMMUTABLE or"))
        assertFalse(everything.contains("FLAG_MUTABLE"))
        assertEquals(1, code("AndroidAlarms.kt").count("Intent(context, ScheduledReceiver::"))
        assertEquals(1, code("AndroidAlarms.kt").count(" Intent("))
        val tap = code("NotificationTapActivity.kt")
        assertEquals(1, tap.count("Intent(context, NotificationTapActivity::"))
        assertEquals(1, tap.count(" Intent("))
    }

    @Test
    fun twoIdsHaveTwoIntents() {
        val tap = code("NotificationTapActivity.kt")
        assertEquals(1, tap.count("PendingIntent.getActivity(context, id, intent, flags)"))
        val alarms = code("AndroidAlarms.kt")
        assertEquals(1, alarms.count("PendingIntent.getBroadcast(context, id, intent, flags)"))
        assertEquals(1, alarms.count("PendingIntent.getBroadcast(context, id, intent(), flags)"))
    }

    @Test
    fun aTapCarriesTwoNumbersOnly() {
        val tap = code("NotificationTapActivity.kt")
        assertEquals(2, tap.count(".putExtra("))
        assertEquals(1, tap.count(".putExtra(EXTRA_ID, id)"))
        assertEquals(1, tap.count(".putExtra(EXTRA_PLACE, place)"))
        val reads = Regex("""\.(get\w*Extra\w*|extras|data|action|clipData)\b""").findAll(tap)
        val names = reads.map { it.groupValues[1] }.toList()
        assertEquals(listOf("getIntExtra", "getLongExtra"), names)
    }

    @Test
    fun theTapActivityAlwaysEnds() {
        val tap = code("NotificationTapActivity.kt")
        assertEquals(1, tap.count("finish()"))
        assertEquals(1, tap.count("getLaunchIntentForPackage(packageName)?.let(::startActivity)"))
        assertFalse(tap.contains("setContentView"))
    }

    @Test
    fun eachPlaceHasItsOwnIntent() {
        val tap = code("NotificationTapActivity.kt")
        assertEquals(1, tap.count(".setIdentifier(place.toString())"))
        assertFalse("an alarm is found by its id alone",
            code("AndroidAlarms.kt").contains("setIdentifier"))
    }

    @Test
    fun anAlarmCountsFromThePhonesStart() {
        val alarms = code("AndroidAlarms.kt")
        assertEquals(1, alarms.count("AlarmManager.ELAPSED_REALTIME_WAKEUP,"))
        assertEquals(1, alarms.count("SystemClock.elapsedRealtime() + afterMs,"))
        assertFalse(alarms.contains("currentTimeMillis"))
    }

    @Test
    fun theNotificationHasItsTextAndImportance() {
        val poster = code("AndroidPoster.kt")
        assertEquals(1, poster.count("plan.text?.let { builder.setContentText(it) }"))
        assertEquals(1, poster.count("importance(plan.importance)"))
        val map = mapOf("Silent" to "LOW", "Normal" to "DEFAULT", "Urgent" to "HIGH")
        for ((ours, androids) in map) {
            val line = "Importance.$ours -> NotificationManager.IMPORTANCE_$androids\n"
            assertEquals(ours, 1, poster.count(line))
        }
    }

    @Test
    fun anAlarmIsInexact() {
        assertEquals(1, everything.count("setAndAllowWhileIdle("))
        for (call in listOf("setExact", "setAlarmClock", "setRepeating", "setInexactRepeating")) {
            assertFalse(call, everything.contains(call))
        }
    }

    @Test
    fun anAlarmsIntentGoesFirst() {
        val cancel = code("AndroidAlarms.kt").substringAfter("override fun cancel")
        val intent = cancel.indexOf("operation.cancel()")
        val alarm = cancel.indexOf("manager.cancel(operation)")
        assertTrue(intent in 0 until alarm)
        assertTrue(cancel.contains("PendingIntent.FLAG_NO_CREATE"))
    }

    @Test
    fun theNotificationIsBuiltFromTheSharedParts() {
        val poster = code("AndroidPoster.kt")
        assertEquals(1, poster.count("parts.builder(plan.channelId, plan.title)"))
        val lockScreen = "builder, plan.channelId, plan.visibility, plan.publicTitle"
        assertEquals(1, poster.count("parts.setVisibility($lockScreen)"))
        for (call in listOf("setSmallIcon", "setPublicVersion", "Notification.Builder(")) {
            assertFalse(call, everything.contains(call))
        }
        assertEquals(1, everything.count("setVisibility("))
    }

    @Test
    fun theNotificationStaysOnThePhoneAndGoesWithATap() {
        val poster = code("AndroidPoster.kt")
        assertEquals(1, poster.count(".setLocalOnly(true)"))
        assertEquals(1, poster.count(".setAutoCancel(true)"))
        assertEquals(1, poster.count(".setContentIntent(TapIntent.make(context, id, plan.place))"))
        for (call in listOf("setColor", "setCategory", "setOngoing", "setTimeout", "setTicker")) {
            assertFalse(call, poster.contains(call))
        }
    }

    @Test
    fun oneSetOfNotificationsServesTheProcess() {
        assertFalse("the shared one has it", everything.contains("NotificationManager::class"))
        assertEquals(1, everything.count("TaggedNotifications(context, TAG)"))
        assertEquals(1, everything.count("notifications.post(id, build(id, plan))"))
        assertEquals(1, everything.count("= AndroidPoster("))
        assertEquals(1, code("AndroidPlatform.kt").count("make(context.applicationContext)"))
        assertFalse("the app's own are not touched", everything.contains("cancelAll()"))
    }

    @Test
    fun anAlarmsPostIsOffTheMainThread() {
        val receiver = code("ScheduledReceiver.kt")
        assertEquals(1, receiver.count("goAsync()"))
        val start = "thread(isDaemon = true, name = THREAD_NAME) {"
        assertEquals(1, receiver.count(start))
        val work = receiver.substringAfter(start)
        assertTrue(work.contains("alarmFired(mark, message) { broadcast?.finish() }"))
        assertEquals(1, receiver.count("alarmFired("))
    }

    @Test
    fun onlyThePluginIsPublic() {
        for (file in MainSources.files()) {
            val public = Regex("(?m)^(fun |val |var |const |class |object |sealed |enum |data )")
                .findAll(MainSources.stripComments(file.readText())).count()
            assertEquals(file.name, if (file.name == "NotificationsPlugin.kt") 1 else 0, public)
        }
    }
}
