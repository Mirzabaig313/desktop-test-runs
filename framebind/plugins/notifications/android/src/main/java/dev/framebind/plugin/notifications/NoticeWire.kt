package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.MessageWriter

/** The methods, replies and event of the channel; [NoticeRequests] reads the requests. */
internal object NoticeWire {
    const val CHANNEL = "framebind.notifications"

    const val VERSION = 1

    const val SHOW = 1
    const val SCHEDULE = 2
    const val REMOVE = 3
    const val CLEAR = 4
    const val ACCESS = 5
    const val REQUEST_ACCESS = 6
    const val OPEN_SETTINGS = 7
    const val ABILITIES = 8

    const val TAPPED = 1

    const val OUTCOME_DONE = 0
    const val OUTCOME_NOTIFICATIONS_OFF = 1
    const val OUTCOME_CHANNEL_OFF = 2

    fun outcomeReply(outcome: Int): ByteArray = MessageWriter().u8(outcome).finish()

    fun accessReply(state: Int): ByteArray = MessageWriter().u8(state).finish()

    fun openedReply(opened: Boolean): ByteArray = MessageWriter().bool(opened).finish()

    fun abilitiesReply(abilities: Abilities): ByteArray = MessageWriter()
        .u8(VERSION)
        .bool(abilities.hidesOnLockScreen)
        .bool(abilities.schedulesWhileClosed)
        .bool(abilities.tellsPlaceOfTap)
        .bool(abilities.reportsWhenOff)
        .bool(abilities.asksPermission)
        .finish()

    fun tapped(tap: Tap): ByteArray =
        MessageWriter().u8(VERSION).u32(tap.id.toLong()).u32(tap.place).finish()
}

/** As the Rust `Abilities`. */
internal class Abilities(
    val hidesOnLockScreen: Boolean,
    val schedulesWhileClosed: Boolean,
    val tellsPlaceOfTap: Boolean,
    val reportsWhenOff: Boolean,
    val asksPermission: Boolean,
)
