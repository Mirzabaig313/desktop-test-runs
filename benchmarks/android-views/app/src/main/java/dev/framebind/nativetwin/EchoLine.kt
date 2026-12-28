package dev.framebind.nativetwin

fun interface GraphemeCounter {
    fun count(s: CharSequence): Int
}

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

    fun line(emailText: CharSequence): String =
        "name $name · email $email <$emailText> · note $note"
}
