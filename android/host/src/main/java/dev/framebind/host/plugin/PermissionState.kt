package dev.framebind.host.plugin

/**
 * The state of a runtime permission, from [PluginHost.permissionState] and
 * [PluginHost.requestPermissionState]. The codes equal those of Rust's
 * `framebind_core::plugin::PermissionState`. None is 0, so that a reply full of zeros never reads
 * as a grant.
 */
object PermissionState {
    const val GRANTED = 1

    /** Not granted. A request may show the system's dialog. */
    const val DENIED = 2

    /**
     * Refused for good: the system shows no dialog any more, and only the app's settings page
     * changes it. Only [PluginHost.requestPermissionState] answers it.
     */
    const val BLOCKED = 3

    /**
     * The app's merged manifest does not request the permission, which is a mistake in the build.
     */
    const val NOT_DECLARED = 4
}
