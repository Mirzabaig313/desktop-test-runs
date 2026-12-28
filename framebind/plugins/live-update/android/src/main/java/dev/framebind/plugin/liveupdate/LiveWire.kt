package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.MessageWriter

/** The methods and replies of the channel; [LiveContentModel] reads the requests. */
internal object LiveWire {
    const val CHANNEL = "framebind.live_update"

    const val ACCESS = 1
    const val REQUEST_NOTIFICATIONS = 2
    const val OPEN_PROMOTION_SETTINGS = 3
    const val SET_CHANNEL_NAME = 4
    const val SHOW = 5
    const val END = 6
    const val END_ALL = 7

    /** 0 means the user allows Live Updates, not that a notification is promoted. */
    const val PROMOTION_ACCESS_ALLOWED = 0
    const val PROMOTION_ACCESS_NOT_ALLOWED = 1
    const val PROMOTION_ACCESS_UNSUPPORTED = 2

    const val OUTCOME_SHOWN = 0
    const val OUTCOME_NOTIFICATIONS_OFF = 1
    const val OUTCOME_CHANNEL_OFF = 2
    const val OUTCOME_REMOVED = 3

    const val PROMOTION_PROMOTED = 0
    const val PROMOTION_REQUESTED = 1
    const val PROMOTION_NOT_ALLOWED = 2
    const val PROMOTION_UNSUPPORTED = 3

    fun accessReply(notifications: Boolean, promotion: Int, platformLevel: Long): ByteArray =
        MessageWriter().bool(notifications).u8(promotion).u32(platformLevel).finish()

    fun openedReply(opened: Boolean): ByteArray = MessageWriter().bool(opened).finish()

    fun showReply(outcome: Int, promotion: Int): ByteArray =
        MessageWriter().u8(outcome).u8(promotion).finish()
}
