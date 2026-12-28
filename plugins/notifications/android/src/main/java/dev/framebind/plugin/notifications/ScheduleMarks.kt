package dev.framebind.plugin.notifications

import android.content.SharedPreferences

/**
 * Which alarm of each id counts. An alarm shows its notification only while its mark is the one
 * stored here, and a removal, show or new schedule takes the mark away before cancelling the alarm,
 * so an alarm already on its way shows nothing. Stored in a private file, since an alarm can start
 * a new process. The file holds ids and numbers only. Thread-safe.
 */
internal class ScheduleMarks(open: () -> SharedPreferences) {
    /** Reads the file at first use. */
    private val preferences by lazy(open)

    private val lock = Any()

    private var made = 0L
    private var saved = 0L

    fun renew(id: Int): Long = synchronized(lock) {
        val mark = preferences.getLong(LAST, NO_MARK) + 1
        preferences.edit().putLong(LAST, mark).putLong(key(id), mark).apply()
        made++
        mark
    }

    fun isCurrent(id: Int, mark: Long): Boolean =
        mark != NO_MARK && preferences.getLong(key(id), NO_MARK) == mark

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
     * Not on the main thread. Waits until all changes are on disk; false if the disk refused. An
     * empty `commit` writes what an earlier `apply` left.
     */
    fun save(): Boolean {
        val upTo = synchronized(lock) { made.also { if (saved == it) return true } }
        val isSaved = preferences.edit().commit()
        if (isSaved) synchronized(lock) { saved = maxOf(saved, upTo) }
        return isSaved
    }

    private fun key(id: Int) = "id_$id"

    companion object {
        const val FILE = "dev.framebind.plugin.notifications.schedules"

        const val NO_MARK = 0L

        private const val LAST = "last"
    }
}
