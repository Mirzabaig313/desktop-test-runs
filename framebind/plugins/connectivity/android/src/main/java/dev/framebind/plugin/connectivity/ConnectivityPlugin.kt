package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The connectivity plugin's Kotlin half, channel `framebind.connectivity`. The Rust crate
 * `framebind-plugin-connectivity` documents the wire.
 *
 * While Rust listens, a `changed` event is sent when online, metered or the kind changes. The first
 * report after each listen is always sent. Everything runs on the main thread, so nothing is
 * locked. The plugin reads no network name or identifier.
 */
class ConnectivityPlugin internal constructor(
    private val makeSource: (PluginHost) -> NetworkSource,
) : Plugin {
    constructor() : this({ host -> AndroidNetworkSource(host.activity) })

    override val channel = CHANNEL
    override val runsOnMain = true
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private class Session(val host: PluginHost, val source: NetworkSource)

    private var session: Session? = null

    private var watch: Watch? = null

    override fun onAttach(host: PluginHost) {
        session = Session(host, makeSource(host))
    }

    /** A listen may get no unlisten at shutdown. */
    override fun onDetach() {
        stopWatching()
        session = null
    }

    /** A thrown failure is answered by the bridge with its class name only. */
    override fun onCall(call: PluginCall) {
        val current = session ?: return call.error(ERROR_FAILED, "detached")
        when (call.method) {
            ConnectivityModel.STATE -> state(call, current.source)
            else -> call.unknownMethod()
        }
    }

    private fun state(call: PluginCall, source: NetworkSource) {
        try {
            ConnectivityModel.readStateRequest(call.payload)
        } catch (e: DecodeException) {
            return call.badMessage()
        }
        call.reply(ConnectivityModel.write(source.current()))
    }

    override fun onListen() {
        val current = session ?: return
        if (watch != null) return
        val next = Watch(current.host)
        watch = next
        try {
            current.source.register(next::report)
        } catch (e: RuntimeException) {
            watch = null
            throw e
        }
    }

    override fun onUnlisten() = stopWatching()

    private fun stopWatching() {
        if (watch == null) return
        watch = null
        session?.source?.unregister()
    }

    /** One registration. A report Android had queued before the unregister sends nothing. */
    private inner class Watch(private val host: PluginHost) {
        private var last: ConnectivityState? = null

        fun report(state: ConnectivityState) {
            if (watch !== this || state == last) return
            last = state
            host.emit(ConnectivityModel.EVENT_CHANGED, ConnectivityModel.write(state))
        }
    }

    companion object {
        const val CHANNEL = "framebind.connectivity"

        const val MAX_MESSAGE_BYTES = ConnectivityModel.MAX_MESSAGE_BYTES

        const val SENSITIVE = false

        private const val ERROR_FAILED = -1
    }
}
