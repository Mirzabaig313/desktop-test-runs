package dev.framebind.composetwin

/** What the access line and the answer to Start's permission request read. */
class AccessRead(val notificationsOn: Boolean, val promotion: PromotionAccess)

/**
 * The reads of the Live Updates plugin's `access` and `requestNotifications`, in its order: the
 * app's notification setting, only when the permission is granted, then the user's promotion
 * choice from API 36 on, whatever the first answer was.
 */
object LiveAccess {
    fun read(notifications: LiveNotifications, platformLevel: Int, granted: Boolean): AccessRead {
        val on = granted && notifications.areEnabled()
        return AccessRead(on, promotionAccess(notifications, platformLevel))
    }

    private fun promotionAccess(
        notifications: LiveNotifications,
        platformLevel: Int,
    ): PromotionAccess = when {
        platformLevel < LiveUpdateModel.PROMOTION_API -> PromotionAccess.UNSUPPORTED
        notifications.canPostPromoted() -> PromotionAccess.ALLOWED
        else -> PromotionAccess.NOT_ALLOWED
    }
}
