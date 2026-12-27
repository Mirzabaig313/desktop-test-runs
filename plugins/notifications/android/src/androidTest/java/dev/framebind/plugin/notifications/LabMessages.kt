package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MessageWriter

/** What a row shows. [lock] is the byte of the wire: 0 hidden, 1 unless the user hides, 2 shown. */
internal class LabNotice(
    val title: String,
    val text: String? = null,
    val channel: String = "default",
    val channelName: String? = null,
    val importance: Int = 1,
    val place: Long = 0,
    val lock: Int = 0,
    val publicTitle: String? = null,
)

/** One message to a plugin of the app. */
internal class LabCall(val plugin: Int, val method: Int, val payload: ByteArray)

/**
 * The messages the Rust halves send, written from the heads of `plugins/notifications` and
 * `plugins/live-update`'s `wire-vectors.txt`.
 */
internal object LabMessages {
    const val NOTICES = 0
    const val LIVE = 1

    /** The Live Updates plugin's methods; its own names are not seen from here. */
    private const val LIVE_SHOW = 5
    private const val LIVE_END = 6
    private const val LIVE_END_ALL = 7
    private const val LIVE_STALE_MS = 120_000L

    fun show(id: Int, notice: LabNotice) = notices(
        NoticeWire.SHOW, write(MessageWriter().u8(1).u32(id.toLong()), notice),
    )

    fun schedule(id: Int, afterMs: Long, notice: LabNotice) = notices(
        NoticeWire.SCHEDULE,
        write(MessageWriter().u8(1).u32(id.toLong()).u32(afterMs), notice),
    )

    fun remove(id: Int) = notices(NoticeWire.REMOVE, MessageWriter().u32(id.toLong()).finish())

    fun clear() = notices(NoticeWire.CLEAR, ByteArray(0))

    /** A live update with a title alone, hidden on a locked screen. */
    fun liveShow(id: Int, title: String) = LabCall(
        LIVE, LIVE_SHOW,
        MessageWriter().u32(id.toLong()).str(title).none().none().u8(0).none().u8(0)
            .u32(LIVE_STALE_MS).finish(),
    )

    fun liveEnd(id: Int) = LabCall(LIVE, LIVE_END, MessageWriter().u32(id.toLong()).finish())

    fun liveEndAll() = LabCall(LIVE, LIVE_END_ALL, ByteArray(0))

    private fun notices(method: Int, payload: ByteArray) = LabCall(NOTICES, method, payload)

    private fun write(writer: MessageWriter, notice: LabNotice): ByteArray {
        writer.str(notice.channel)
        option(writer, notice.channelName)
        writer.u8(notice.importance).str(notice.title)
        option(writer, notice.text)
        writer.u32(notice.place).u8(notice.lock)
        if (notice.lock == 1) option(writer, notice.publicTitle)
        return writer.finish()
    }

    private fun option(writer: MessageWriter, text: String?) {
        if (text == null) writer.none() else writer.some().str(text)
    }
}
