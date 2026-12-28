package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.Visibility

/** What to post, as plain values, so that JVM tests can check the lock screen settings. */
internal class PostPlan(
    val channelId: String,
    val channelName: String?,
    val importance: Importance,
    val title: String,
    val text: String?,
    /** Given back to the app on a tap. */
    val place: Long,
    val visibility: Visibility,
    val publicTitle: String?,
) {
    override fun toString(): String =
        "PostPlan(titleBytes=${OutsideText.utf8Length(title)}, " +
            "textBytes=${text?.let(OutsideText::utf8Length)}, place=$place, " +
            "visibility=$visibility, hasPublicTitle=${publicTitle != null})"

    companion object {
        /** Keeps channels apart from the app's own. */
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
