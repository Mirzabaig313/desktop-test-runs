package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Test

class EchoLineTest {
    private val codePoints = GraphemeCounter { s -> s.codePoints().count().toInt() }

    @Test
    fun starts_empty_as_the_gallery() {
        assertEquals("name 0 · email 0 <> · note 0", EchoLine(codePoints).line(""))
    }

    @Test
    fun counts_each_field_with_the_counter_and_shows_the_email() {
        val e = EchoLine(codePoints)
        e.nameChanged("Al")
        e.emailChanged("ana@example.com")
        e.noteChanged("one")
        assertEquals("name 2 · email 15 <ana@example.com> · note 3", e.line("ana@example.com"))
    }

    @Test
    fun the_counts_come_from_the_injected_counter() {
        val e = EchoLine { 7 }
        e.nameChanged("x")
        assertEquals("name 7 · email 0 <> · note 0", e.line(""))
    }

    @Test
    fun only_the_name_email_and_note_have_setters() {
        val setters = EchoLine::class.java.declaredMethods
            .map { it.name }
            .filter { it.endsWith("Changed") }
        assertEquals(listOf("emailChanged", "nameChanged", "noteChanged"), setters.sorted())
    }
}
