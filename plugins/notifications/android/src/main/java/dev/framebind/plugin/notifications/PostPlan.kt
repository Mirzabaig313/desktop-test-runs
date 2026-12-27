package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.Visibility

/**
 * What to post for one notification, as plain values: [AndroidPoster] only applies it, so the JVM
 * tests hold the lock screen's part, which a stand-in for `Notification` could not show. The texts
 * leave the app; [toString] prints none.
 */
internal class PostPlan(
    /** Android's id of the channel, which begins with the plugin's name. */
    val channelId: String,
    /** Null for the app's label. */
    val channelName: String?,
    val importance: Importance,
    val title: String,
    val text: String?,
    /** What a tap gives back to the app. */
    val place: Long,
    val visibility: Visibility,
    /** The one line of the public version; null for none. */
    val publicTitle: String?,
) {
    override fun toString(): String =
        "PostPlan(titleBytes=${OutsideText.utf8Length(title)}, " +
            "textBytes=${text?.let(OutsideText::utf8Length)}, place=$place, " +
            "visibility=$visibility, hasPublicTitle=${publicTitle != null})"

    companion object {
        /** Before each channel id, so that none meets a channel of the app's own. */
        const val CHANNEL_PREFIX = "${NoticeWire.CHANNEL}."

        fun of(notice: Notice): PostPlan {
            val lockScreen = notice.lockScreen
            return PostPlan(
                channelId = CHANNEL_PREFIX + notice.channel.id,
                channelName = notice.channel.name,
                importance = notice.channel.importance,
                title = notice.title,
                text = notice.text,
                place = notice.place,
                visibility = when (lockScreen) {
                    LockScreen.Hidden -> Visibility.Secret
                    is LockScreen.UnlessUserHides -> Visibility.Private
                    LockScreen.Shown -> Visibility.Public
                },
                publicTitle = (lockScreen as? LockScreen.UnlessUserHides)?.publicTitle,
            )
        }
    }
}
