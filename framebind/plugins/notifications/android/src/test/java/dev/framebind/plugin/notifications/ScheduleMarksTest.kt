package dev.framebind.plugin.notifications

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The marks: which alarm counts, at once in the process and, once saved, in the next one. */
class ScheduleMarksTest {
    private val disk = FakeDisk()

    /** The marks of a new process. */
    private fun marks() = ScheduleMarks { FakePreferences(disk) }

    @Test
    fun aNewMarkTakesTheOldOnesPlace() {
        val marks = marks()
        val first = marks.renew(1)
        val second = marks.renew(1)
        assertNotEquals(first, second)
        assertFalse(marks.isCurrent(1, first))
        assertTrue(marks.isCurrent(1, second))
        assertFalse(marks.isCurrent(2, second))
    }

    @Test
    fun aRevokedMarkIsNeverGivenAgain() {
        val marks = marks()
        val first = marks.renew(1)
        marks.revoke(listOf(1, 2))
        assertFalse(marks.isCurrent(1, first))
        assertTrue(marks.save())
        assertNotEquals("in the next run either", first, marks().renew(1))
    }

    @Test
    fun aSavedChangeHoldsInTheNextRun() {
        val marks = marks()
        val mark = marks.renew(1)
        assertTrue(marks.save())
        assertTrue(marks().isCurrent(1, mark))
        marks.revoke(listOf(1))
        assertTrue(marks.save())
        assertFalse(marks().isCurrent(1, mark))
    }

    @Test
    fun aFullDiskIsSaidUntilItIsWritten() {
        val marks = marks()
        assertTrue(marks.save())
        val mark = marks.renew(1)
        assertTrue(marks.save())
        disk.isFull = true
        marks.revoke(listOf(1))
        assertFalse(marks.save())
        assertFalse("not forgotten by a second look", marks.save())
        disk.isFull = false
        assertTrue(marks.save())
        assertFalse(marks().isCurrent(1, mark))
    }

    @Test
    fun nothingToSaveNeedsNoDisk() {
        disk.isFull = true
        val marks = marks()
        marks.revoke(NoticeRequests.EVERY_ID)
        assertTrue(marks.save())
    }

    @Test
    fun theFileHoldsNumbersOnly() {
        val marks = marks()
        marks.renew(3)
        marks.renew(4)
        marks.save()
        assertEquals(mapOf("last" to 2L, "id_3" to 1L, "id_4" to 2L), disk.stored)
    }
}
