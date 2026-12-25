package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The connectivity plugin's Kotlin half, on channel `framebind.connectivity`; its Rust half is
 * the `framebind-plugin-connectivity` crate (`plugins/connectivity/rust`), which documents the
 * method, the event and the wire (`plugins/connectivity/wire-vectors.txt` holds both halves to
 * one layout). An app lists `ConnectivityPlugin()` in its `HostActivity`'s `plugins`.
 *
 * `state` answers the default network's summary at any time, listening or not. While Rust
 * listens, a default network callback is registered and a `changed` event is sent each time
 * online, metered or the kind changes; a report that repeats the last one sends nothing. The
 * first report after each listen is always sent.
 *
 * Threads: everything runs on the main thread ([runsOnMain] is true): the calls, which make one
 * short binder read each, the hooks and the network callback. So the fields need no lock.
 *
 * Privacy: the plugin reads no network name or identifier, and sends three values only.
 */
class ConnectivityPlugin internal constructor(
    private val makeSource: (PluginHost) -> NetworkSource,
) : Plugin {
    /** The plugin on the phone's `ConnectivityManager`. */
    constructor() : this({ host -> AndroidNetworkSource(host.activity) })

    override val channel = CHANNEL
    override val runsOnMain = true
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** What `onAttach` made: the host and the network source. */
    private class Session(val host: PluginHost, val source: NetworkSource)

    private var session: Session? = null

    /** The registration in place while Rust listens; null otherwise. */
    private var watch: Watch? = null

    /** Main thread. */
    override fun onAttach(host: PluginHost) {
        session = Session(host, makeSource(host))
    }

    /** Main thread. A listen may get no unlisten at shutdown, so the callback goes here too. */
    override fun onDetach() {
        stopWatching()
        session = null
    }

    /** Main thread. A thrown failure is answered by the bridge with its class name only. */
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

    /** Main thread. */
    override fun onListen() {
        val current = session ?: return
        if (watch != null) return
        val next = Watch(current.host)
        watch = next
        try {
            current.source.register(next::report)
        } catch (e: RuntimeException) {
            // Nothing was registered, so an unlisten has nothing to remove.
            watch = null
            throw e
        }
    }

    /** Main thread. */
    override fun onUnlisten() = stopWatching()

    private fun stopWatching() {
        if (watch == null) return
        watch = null
        session?.source?.unregister()
    }

    /**
     * One registration. A report that reaches it after it was replaced or removed (one Android
     * had queued before the unregister) sends nothing.
     */
    private inner class Watch(private val host: PluginHost) {
        private var last: ConnectivityState? = null

        fun report(state: ConnectivityState) {
            if (watch !== this || state == last) return
            last = state
            host.emit(ConnectivityModel.EVENT_CHANGED, ConnectivityModel.write(state))
        }
    }

    companion object {
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = "framebind.connectivity"

        /** The Rust `Channel::max_message`: [ConnectivityModel.MAX_MESSAGE_BYTES]. */
        const val MAX_MESSAGE_BYTES = ConnectivityModel.MAX_MESSAGE_BYTES

        /** The Rust `Channel::sensitive`: the network's summary is not sensitive. */
        const val SENSITIVE = false

        /**
         * The plugin error of a call that reached the plugin before `onAttach`; its message is
         * "detached".
         */
        private const val ERROR_FAILED = -1
    }
}
