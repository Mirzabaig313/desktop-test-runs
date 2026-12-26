package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.MessageWriter

/**
 * The method numbers and the replies of the channel `framebind.live_update`, the Kotlin twin of
 * the Rust crate's `wire.rs`. `plugins/live-update/wire-vectors.txt` holds both halves to one
 * layout. The requests are read by [LiveContentModel]; this file writes the replies.
 */
internal object LiveWire {
    const val CHANNEL = "framebind.live_update"

    const val ACCESS = 1
    const val REQUEST_NOTIFICATIONS = 2
    const val OPEN_PROMOTION_SETTINGS = 3
    const val SET_CHANNEL_NAME = 4
    const val SHOW = 5
    const val END = 6
    const val END_ALL = 7

    /**
     * The `promotion` byte of an access reply: the Rust `PromotionAccess` (`Allowed`,
     * `NotAllowed`, `Unsupported`) as 0, 1 and 2. 0 means the user allows Live Updates for the
     * app, not that a posted notification is promoted.
     */
    const val PROMOTION_ACCESS_ALLOWED = 0
    const val PROMOTION_ACCESS_NOT_ALLOWED = 1
    const val PROMOTION_ACCESS_UNSUPPORTED = 2

    /** The `outcome` byte of a show reply, as the Rust wire reader names it. */
    const val OUTCOME_SHOWN = 0
    const val OUTCOME_NOTIFICATIONS_OFF = 1
    const val OUTCOME_CHANNEL_OFF = 2
    const val OUTCOME_REMOVED = 3

    /** The `promotion` byte of a show reply: the Rust `Promotion` as 0 to 3. */
    const val PROMOTION_PROMOTED = 0
    const val PROMOTION_REQUESTED = 1
    const val PROMOTION_NOT_ALLOWED = 2
    const val PROMOTION_UNSUPPORTED = 3

    /**
     * The reply of `access` and `request_notifications`: whether notifications are allowed, one of
     * the `PROMOTION_ACCESS_*` bytes and the platform's API level (the Rust
     * `Access::platform_level`).
     */
    fun accessReply(notifications: Boolean, promotion: Int, platformLevel: Long): ByteArray =
        MessageWriter().bool(notifications).u8(promotion).u32(platformLevel).finish()

    /** The reply of `open_promotion_settings`: whether the settings page was started. */
    fun openedReply(opened: Boolean): ByteArray = MessageWriter().bool(opened).finish()

    /** The reply of a show: one of the `OUTCOME_*` bytes and one of the `PROMOTION_*` bytes. */
    fun showReply(outcome: Int, promotion: Int): ByteArray =
        MessageWriter().u8(outcome).u8(promotion).finish()
}
