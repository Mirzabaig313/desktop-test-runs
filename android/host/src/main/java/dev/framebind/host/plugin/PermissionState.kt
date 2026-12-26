package dev.framebind.host.plugin

/**
 * The state of one runtime permission, as [PluginHost.permissionState] and
 * [PluginHost.requestPermissionState] answer it. The twin of the Rust
 * `framebind_core::plugin::PermissionState`: a plugin's reply carries the code as one byte, and
 * the Rust half reads it with `PermissionState::from_wire`, which refuses any other byte. The
 * codes are listed once, in `plugins/permission-states.txt`, which the Rust test and
 * `PermissionStatesTest` both read. No state has the code 0, so a reply left zero-filled never
 * reads as a grant.
 */
object PermissionState {
    /** Granted: the capability may be used. */
    const val GRANTED = 1

    /** Not granted, and a request may show the system's dialog. */
    const val DENIED = 2

    /**
     * Refused, and the system shows no dialog any more: only the app's settings page changes
     * it. Only [PluginHost.requestPermissionState] answers it, by the rule in its KDoc.
     */
    const val BLOCKED = 3

    /**
     * The app's merged manifest does not request the permission: a build mistake, answered
     * without asking.
     */
    const val NOT_DECLARED = 4
}
