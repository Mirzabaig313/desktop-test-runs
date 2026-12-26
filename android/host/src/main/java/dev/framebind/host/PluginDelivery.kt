package dev.framebind.host

/** When a call into the host is followed by a posted plugin delivery instead of a frame. */
internal object PluginDelivery {
    /**
     * Whether to post one delivery (`nativePluginDeliver`) after a call into the host: frames
     * run plugin work, and none come without a surface or while the activity is stopped (the
     * host draws nothing in the background, though the surface may live on after `onStop`).
     * A delivery that ran nothing (`quiet`) posts no other, which would only post the next.
     */
    fun posts(hasSurface: Boolean, started: Boolean, quiet: Boolean): Boolean =
        (!hasSurface || !started) && !quiet
}
