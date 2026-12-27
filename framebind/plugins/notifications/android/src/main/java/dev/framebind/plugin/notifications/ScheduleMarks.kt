package dev.framebind.plugin.notifications

import android.content.SharedPreferences

/**
 * Which alarm of each id counts. An alarm carries a number, its mark, and shows its notification
 * only while that mark is the one kept here for its id. A `clear`, a `remove`, a show or a newer
 * schedule takes the mark away before it cancels the alarm, so one that fires at that moment shows
 * nothing, although the system has already sent it.
 *
 * The marks are kept in a file of the app's own ([FILE], private), because such an alarm can reach
 * a new process after the one that cleared has ended. The file holds the ids and the numbers, and
 * no text, time or place.
 *
 * Any thread. [renew] and [revoke] hold at once for every reader in the process and leave the disk
 * to a thread of Android's; [save] waits for it.
 */
internal class ScheduleMarks(open: () -> SharedPreferences) {
    /** Opened at the first use, which reads the file. */
    private val preferences by lazy(open)

    /** Guards the read and the change that make one step, and the two counts. */
    private val lock = Any()

    /** How many changes were made, and how many of them [save] knows to be on the disk. */
    private var made = 0L
    private var saved = 0L

    /** A new mark for [id], in the place of the one it has. */
    fun renew(id: Int): Long = synchronized(lock) {
        val mark = preferences.getLong(LAST, NO_MARK) + 1
        preferences.edit().putLong(LAST, mark).putLong(key(id), mark).apply()
        made++
        mark
    }

    /** Whether [mark] is the one that counts for [id]. */
    fun isCurrent(id: Int, mark: Long): Boolean =
        mark != NO_MARK && preferences.getLong(key(id), NO_MARK) == mark

    /** No alarm of [ids] counts from now on. */
    fun revoke(ids: List<Int>) {
        synchronized(lock) {
            val kept = ids.filter { preferences.contains(key(it)) }
            if (kept.isEmpty()) return
            val editor = preferences.edit()
            kept.forEach { editor.remove(key(it)) }
            editor.apply()
            made++
        }
    }

    /**
     * Not on the main thread. Waits until every change made so far is on the disk; false when the
     * disk refused it. Without a change since the last time it returns at once. A `commit` with
     * nothing in it writes what an earlier `apply` left (`SharedPreferencesImpl.writeToFile`,
     * android-36).
     */
    fun save(): Boolean {
        val upTo = synchronized(lock) { made.also { if (saved == it) return true } }
        val isSaved = preferences.edit().commit()
        if (isSaved) synchronized(lock) { saved = maxOf(saved, upTo) }
        return isSaved
    }

    private fun key(id: Int) = "id_$id"

    companion object {
        /** The preferences file's name. */
        const val FILE = "dev.framebind.plugin.notifications.schedules"

        /** The mark of no alarm. */
        const val NO_MARK = 0L

        /** The key of the last mark given. */
        private const val LAST = "last"
    }
}
