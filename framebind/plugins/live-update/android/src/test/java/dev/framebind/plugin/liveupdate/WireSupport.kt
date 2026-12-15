package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.MessageWriter

/** Hex text to bytes; `-` is an empty payload. */
internal fun hexBytes(hex: String): ByteArray {
    if (hex == "-") return ByteArray(0)
    require(hex.length % 2 == 0) { "odd hex" }
    return ByteArray(hex.length / 2) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
}

/** Bytes to lowercase hex; an empty array is `-`, as the vector file writes it. */
internal fun hexText(bytes: ByteArray): String =
    if (bytes.isEmpty()) "-" else bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

/**
 * A reference writer of the requests, written from the header of `wire-vectors.txt` and not from
 * the code under test, so a vector line checks both the file and [LiveContentModel]'s reader.
 */
internal object ShowEncoder {
    fun show(id: Long, c: LiveContent): ByteArray {
        val w = MessageWriter().u32(id)
        w.str(c.title)
        option(w, c.text)
        option(w, c.chipText)
        progress(w, c.progress)
        if (c.countdownMs == null) w.none() else w.some().u32(c.countdownMs)
        lockScreen(w, c.lockScreen)
        w.u32(c.staleAfterMs)
        return w.finish()
    }

    private fun option(w: MessageWriter, text: String?) {
        if (text == null) w.none() else w.some().str(text)
    }

    private fun progress(w: MessageWriter, p: Progress) {
        when (p) {
            Progress.None -> w.u8(0)
            Progress.Indeterminate -> w.u8(1)
            is Progress.Determinate -> w.u8(2).u32(p.value).u32(p.max)
            is Progress.Journey -> {
                w.u8(3).u32(p.value).listLen(p.segments.size)
                p.segments.forEach { w.u32(it.length).u32(it.color) }
                w.listLen(p.points.size)
                p.points.forEach { w.u32(it.position).u32(it.color) }
            }
        }
    }

    private fun lockScreen(w: MessageWriter, lock: LockScreen) {
        when (lock) {
            LockScreen.Hidden -> w.u8(0)
            is LockScreen.UnlessUserHides -> {
                w.u8(1)
                option(w, lock.publicTitle)
            }
            LockScreen.Shown -> w.u8(2)
        }
    }
}

/** Content with only a title: the defaults of the Rust `LiveContent`. */
internal fun content(
    title: String = "Uploading",
    text: String? = null,
    chipText: String? = null,
    progress: Progress = Progress.None,
    countdownMs: Long? = null,
    lockScreen: LockScreen = LockScreen.Hidden,
    staleAfterMs: Long = LiveContentModel.DEFAULT_STALE_AFTER_MS,
) = LiveContent(title, text, chipText, progress, countdownMs, lockScreen, staleAfterMs)

/** A show of [id] with [c], as the wire carries it. */
internal fun showPayload(id: Long, c: LiveContent = content()): ByteArray = ShowEncoder.show(id, c)
