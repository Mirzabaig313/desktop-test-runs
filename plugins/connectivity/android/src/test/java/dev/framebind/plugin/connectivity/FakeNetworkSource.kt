package dev.framebind.plugin.connectivity

/**
 * A [NetworkSource] for the JVM tests: [state] is what `current` reads, and [push] calls the
 * last registered callback, even after `unregister`, as a callback Android had already queued
 * would run.
 */
internal class FakeNetworkSource(
    var state: ConnectivityState = ConnectivityModel.NO_NETWORK,
) : NetworkSource {
    var registers = 0
        private set
    var unregisters = 0
        private set
    var reads = 0
        private set
    private var callback: ((ConnectivityState) -> Unit)? = null

    override fun current(): ConnectivityState {
        reads++
        return state
    }

    override fun register(onChange: (ConnectivityState) -> Unit) {
        registers++
        callback = onChange
    }

    override fun unregister() {
        unregisters++
    }

    /** Android reports [next] for the default network. */
    fun push(next: ConnectivityState) {
        callback?.invoke(next)
    }
}
