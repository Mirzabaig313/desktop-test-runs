package dev.framebind.plugin.connectivity

/** [push] calls the last callback even after `unregister`, as a report Android had queued would. */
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

    fun push(next: ConnectivityState) {
        callback?.invoke(next)
    }
}
