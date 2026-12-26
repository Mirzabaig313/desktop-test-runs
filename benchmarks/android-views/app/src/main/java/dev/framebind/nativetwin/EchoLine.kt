package dev.framebind.nativetwin

/**
 * Counts the user-perceived characters (graphemes) of a text: the gallery's
 * `unicode_segmentation` `graphemes(true)` in fields.rs. Injected, so the JVM tests do not
 * depend on the JVM's break iterator, which is not the phone's ICU.
 */
fun interface GraphemeCounter {
    fun count(s: CharSequence): Int
}

/**
 * The Fields page's echo line (crates/framebind-gallery/src/fields.rs `Echo`, `echo_line`):
 * the name's, the email's and the note's length in graphemes, and the email's text. It keeps
 * the counts only; the email's text is passed in when the line is built, so no field here
 * holds user text. There is no setter for the password: nothing of it, not even its length,
 * can reach the line.
 */
class EchoLine(private val counter: GraphemeCounter) {
    private var name = 0
    private var email = 0
    private var note = 0

    fun nameChanged(text: CharSequence) {
        name = counter.count(text)
    }

    fun emailChanged(text: CharSequence) {
        email = counter.count(text)
    }

    fun noteChanged(text: CharSequence) {
        note = counter.count(text)
    }

    /** Built once per change, as the gallery's memo is. */
    fun line(emailText: CharSequence): String =
        "name $name · email $email <$emailText> · note $note"
}
