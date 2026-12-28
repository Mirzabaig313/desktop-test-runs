package dev.framebind.host

internal object PluginDelivery {
    /**
     * Whether to post a plugin delivery after a call into the host. Frames run the plugin work, but
     * none come without a surface or while the activity is stopped. After a delivery that had
     * nothing to run ([quiet]) no other is posted, since they would never end.
     */
    fun posts(hasSurface: Boolean, started: Boolean, quiet: Boolean): Boolean =
        (!hasSurface || !started) && !quiet
}
