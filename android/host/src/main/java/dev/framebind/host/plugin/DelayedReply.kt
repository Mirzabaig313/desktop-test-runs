package dev.framebind.host.plugin

import java.util.concurrent.RejectedExecutionException

/**
 * The answer of a call sent some time after its work: a plugin whose Rust half sends the next call
 * when the last is answered keeps under a rate limit of the system this way, with no timer in Rust.
 */
object DelayedReply {
    /**
     * Any thread. Sends [reply] after [intervalMs], from `plugin-control`, in a block that only
     * replies. It replies at once and throws nothing when [PluginHost.schedule] refuses the block,
     * which it does only with 1,024 blocks of this plugin waiting; after the activity is destroyed
     * `schedule` returns a cancelled future and the answer is moot.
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
