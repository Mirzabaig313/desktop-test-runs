package dev.framebind.plugin.notifications

import android.os.SystemClock
import java.util.UUID

internal class TapLab(private val phone: LabPhone) {

    fun taps(): String {
        tapWhileOpen(Tap(3, 77))
        phone.shell("input keyevent KEYCODE_HOME")
        check(LabPhone.waitFor(OPENS_MS) { !phone.state().isResumed }) { "the app stays in front" }
        tapWhileOpen(Tap(4, 4_294_967_295))
        val isRefused = refusesTheShell()
        val ended = Tap(5, 1)
        val intent = shown(ended)
        val pid = phone.end()
        phone.tap(intent)
        // Asking would start the process.
        SystemClock.sleep(START_MS)
        gives(emptyList(), ended, creations = 1)
        check(phone.state().pid != pid) { "the process is the old one" }
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        if (!isRefused) throw LabSkip("ways=3, and nothing runs as the shell's user here")
        return "ways=3 refused=1"
    }

    private fun shown(tap: Tap) = with(tap) {
        phone.show(id, LabNotice("Tap", place = place))
        phone.awaitHeld(id).notification.contentIntent
            ?: throw LabFailure("$id has no content intent")
    }

    private fun tapWhileOpen(tap: Tap) {
        val intent = shown(tap)
        val before = phone.state()
        phone.tap(intent)
        gives(before.taps, tap, before.creations)
    }

    private fun gives(before: List<Tap>, tap: Tap, creations: Int) {
        LabPhone.waitFor(OPENS_MS) {
            phone.state().let { it.isResumed && it.taps.size > before.size }
        }
        SystemClock.sleep(SECOND_MS)
        val state = phone.state()
        val told = state.taps.drop(before.size)
        check(told.size == 1) { "${tap.id}: told ${told.size} times" }
        check(told.single() == tap) { "${tap.id}: other numbers" }
        check(state.isResumed) { "${tap.id}: the app is not in front" }
        check(state.creations == creations) {
            "${tap.id}: ${state.creations} activities in place of $creations"
        }
    }

    private fun refusesTheShell(): Boolean {
        val before = phone.state()
        val activity = NotificationTapActivity::class.java.name
        val said = phone.asShellUser(
            "am start -n ${phone.packageName}/$activity --ei id 3 --el place 5",
        ) ?: return false
        SystemClock.sleep(SECOND_MS)
        val after = phone.state()
        check(after.taps.size == before.taps.size && after.creations == before.creations) {
            "the shell could start the tap's activity"
        }
        // Must be refused because of the user, not for another reason.
        check("Permission Denial" in said && "uid=2000" in said) {
            "the start was not refused to the shell's user"
        }
        return true
    }

    /**
     * Where the texts can be found in the system's dumps: only the notification service while one
     * shows, nowhere after `clear`.
     */
    fun texts(): String {
        val marker = "zq" + UUID.randomUUID().toString().replace("-", "")
        val notice = LabNotice(marker, text = "$marker $marker")
        phone.show(0, notice)
        phone.shown(phone.send(LabMessages.liveShow(LIVE_ID, marker)).single())
        phone.make(LabMessages.schedule(1, FAR_MS, notice))
        phone.make(LabMessages.schedule(2, SOON_MS, notice))
        phone.awaitHeld(0)
        val waiting = look(marker)
        phone.awaitHeld(2, COMES_MS)
        val shown = look(marker)
        phone.make(LabMessages.liveEndAll())
        phone.make(LabMessages.clear())
        phone.nothingIsLeft()
        val cleared = look(marker)
        val said = "waiting=${words(waiting)} shown=${words(shown)} cleared=${words(cleared)}"
        val isOut = (waiting + shown).any { it !in OF_THE_SERVICE } || cleared.isNotEmpty()
        check(!isOut) { said }
        return said
    }

    private fun look(marker: String): List<String> = PLACES
        .filter { (_, command) -> phone.countLines(command) { marker in it } > 0 }
        .map { (name, _) -> name }

    private fun words(found: List<String>): String =
        PLACES.joinToString(",") { (name, _) -> "$name:${if (name in found) "yes" else "no"}" }

    private companion object {
        const val OPENS_MS = 8_000L
        const val START_MS = 3_000L
        const val SECOND_MS = 1_200L
        const val LIVE_ID = 100
        const val SOON_MS = 6_000L
        const val COMES_MS = 26_000L
        const val FAR_MS = 3_600_000L

        val OF_THE_SERVICE = setOf("notification", "notification_noredact")
        val PLACES = listOf(
            "notification" to "dumpsys notification",
            "notification_noredact" to "dumpsys notification --noredact",
            "alarm" to "dumpsys alarm",
            "intents" to "dumpsys activity intents",
            "broadcasts" to "dumpsys activity broadcasts",
            "log" to ShowLab.LOG,
        )
    }
}
