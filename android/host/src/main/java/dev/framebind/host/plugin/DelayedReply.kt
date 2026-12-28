package dev.framebind.host.plugin

import java.util.concurrent.RejectedExecutionException

/**
 * Answers a call some time after its work. A plugin whose Rust half sends its next call after the
 * answer stays under a rate limit of Android this way.
 */
object DelayedReply {
    /**
     * Any thread. Sends [reply] after [intervalMs], or at once when 1,024 blocks of the plugin
     * already wait ([PluginHost.schedule]).
     */
    fun replyAfterInterval(
        call: PluginCall,
        host: PluginHost,
        intervalMs: Long,
        reply: ByteArray,
    ) {
        try {
            host.schedule(intervalMs) { call.reply(reply) }
        } catch (e: RejectedExecutionException) {
            call.reply(reply)
        }
    }
}
