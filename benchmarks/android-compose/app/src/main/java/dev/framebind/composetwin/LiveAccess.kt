package dev.framebind.composetwin

class AccessRead(val notificationsOn: Boolean, val promotion: PromotionAccess)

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
