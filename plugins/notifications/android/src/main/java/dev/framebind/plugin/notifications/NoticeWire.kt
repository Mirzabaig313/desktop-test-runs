package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MessageWriter

/**
 * The method numbers, the replies and the event of the channel `framebind.notifications`, the
 * Kotlin twin of the Rust crate's `wire.rs`. `plugins/notifications/wire-vectors.txt` holds every
 * half to one layout. The requests are read by [NoticeRequests]; this file writes what goes back.
 */
internal object NoticeWire {
    const val CHANNEL = "framebind.notifications"

    /** The first byte of the messages that can grow. A reader refuses any other number. */
    const val VERSION = 1

    const val SHOW = 1
    const val SCHEDULE = 2
    const val REMOVE = 3
    const val CLEAR = 4
    const val ACCESS = 5
    const val REQUEST_ACCESS = 6
    const val OPEN_SETTINGS = 7
    const val ABILITIES = 8

    /** The event of a tap. */
    const val TAPPED = 1

    /** The byte of a show's and a schedule's reply: the system took it. */
    const val OUTCOME_DONE = 0
    const val OUTCOME_NOTIFICATIONS_OFF = 1
    const val OUTCOME_CHANNEL_OFF = 2

    /** The reply of a show and of a schedule: one of the `OUTCOME_*` bytes. */
    fun outcomeReply(outcome: Int): ByteArray = MessageWriter().u8(outcome).finish()

    /** The reply of `access` and `request-access`: a code of `PermissionState`. */
    fun accessReply(state: Int): ByteArray = MessageWriter().u8(state).finish()

    /** The reply of `open-settings`: whether the page was started. */
    fun openedReply(opened: Boolean): ByteArray = MessageWriter().bool(opened).finish()

    /** The reply of `abilities`. */
    fun abilitiesReply(abilities: Abilities): ByteArray = MessageWriter()
        .u8(VERSION)
        .bool(abilities.hidesOnLockScreen)
        .bool(abilities.schedulesWhileClosed)
        .bool(abilities.tellsPlaceOfTap)
        .bool(abilities.reportsWhenOff)
        .bool(abilities.asksPermission)
        .finish()

    /** The event of [tap]. */
    fun tapped(tap: Tap): ByteArray =
        MessageWriter().u8(VERSION).u32(tap.id.toLong()).u32(tap.place).finish()
}

/** What the system can do with a notification: the Rust `Abilities`. */
internal class Abilities(
    val hidesOnLockScreen: Boolean,
    val schedulesWhileClosed: Boolean,
    val tellsPlaceOfTap: Boolean,
    val reportsWhenOff: Boolean,
    val asksPermission: Boolean,
)
