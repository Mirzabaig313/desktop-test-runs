package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageWriter

/**
 * A reference writer of the requests, written from the header of `wire-vectors.txt` and not from
 * the code under test, so a vector line checks both the file and [NoticeRequests].
 */
internal object RequestWriter {
    fun show(id: Long, notice: Notice): ByteArray =
        write(MessageWriter().u8(1).u32(id), notice)

    fun schedule(id: Long, afterMs: Long, notice: Notice): ByteArray =
        write(MessageWriter().u8(1).u32(id).u32(afterMs), notice)

    fun remove(id: Long): ByteArray = MessageWriter().u32(id).finish()

    private fun write(w: MessageWriter, n: Notice): ByteArray {
        w.str(n.channel.id)
        option(w, n.channel.name)
        w.u8(listOf(Importance.Silent, Importance.Normal, Importance.Urgent)
            .indexOf(n.channel.importance))
        w.str(n.title)
        option(w, n.text)
        w.u32(n.place)
        when (val lock = n.lockScreen) {
            LockScreen.Hidden -> w.u8(0)
            is LockScreen.UnlessUserHides -> {
                w.u8(1)
                option(w, lock.publicTitle)
            }
            LockScreen.Shown -> w.u8(2)
        }
        return w.finish()
    }

    private fun option(w: MessageWriter, text: String?) {
        if (text == null) w.none() else w.some().str(text)
    }
}

/** A notification with only a title: the defaults of the Rust `Notification::fixed`. */
internal fun notice(
    title: String = "Sync finished",
    text: String? = null,
    channel: NoticeChannel = NoticeChannel("default", null, Importance.Normal),
    place: Long = 0,
    lockScreen: LockScreen = LockScreen.Hidden,
) = Notice(channel, title, text, place, lockScreen)

/** The fields of one vector line, and the notification they describe. */
internal class VectorFields(fields: String) {
    private val pairs: Map<String, String> = if (fields == "-") emptyMap() else read(fields)

    fun value(key: String): String = pairs.getValue(key)

    fun flag(key: String): Boolean = value(key).toBooleanStrict()

    fun notice() = notice(
        title = repeated(value("title")),
        text = pairs["text"]?.let(::repeated),
        channel = NoticeChannel(
            id = repeated(pairs["channel"] ?: "default"),
            name = pairs["name"]?.let(::repeated),
            importance = when (pairs["importance"] ?: "normal") {
                "silent" -> Importance.Silent
                "normal" -> Importance.Normal
                "urgent" -> Importance.Urgent
                else -> error("unknown importance")
            },
        ),
        place = pairs["place"]?.toLong() ?: 0,
        lockScreen = lock(pairs["lock"] ?: "hidden"),
    )

    private fun lock(value: String): LockScreen = when {
        value == "hidden" -> LockScreen.Hidden
        value == "shown" -> LockScreen.Shown
        value == "unless-hidden" -> LockScreen.UnlessUserHides(null)
        value.startsWith("unless-hidden:") ->
            LockScreen.UnlessUserHides(repeated(value.substringAfter(':')))
        else -> error("unknown lock")
    }

    private companion object {
        val KEYS = setOf(
            "id", "after", "title", "channel", "name", "importance", "text", "place", "lock",
            "outcome", "state", "opened", "hides_on_lock_screen", "schedules_while_closed",
            "tells_place_of_tap", "reports_when_off", "asks_permission",
        )

        fun read(fields: String): Map<String, String> {
            val out = LinkedHashMap<String, String>()
            for (pair in fields.split(" | ")) {
                val at = pair.indexOf('=')
                require(at > 0) { "no key in a field" }
                val key = pair.substring(0, at)
                require(key in KEYS) { "unknown key $key" }
                require(out.put(key, pair.substring(at + 1)) == null) { "key $key twice" }
            }
            return out
        }

        /** `{n}` after a character stands for that character n times in all. */
        fun repeated(text: String): String = Regex("(.)\\{(\\d+)\\}").replace(text) {
            it.groupValues[1].repeat(it.groupValues[2].toInt())
        }
    }
}
