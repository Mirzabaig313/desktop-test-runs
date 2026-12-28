package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.concurrent.Future

/**
 * What a plugin can do, given to it in [Plugin.onAttach]. All functions work on any thread.
 *
 * Request codes 0x7000 to 0xFFFF belong to the bridge. Do not call `requestPermissions` or
 * `startActivityForResult` on [activity] with one of them. All plugins together can have 36,864
 * requests pending. A further one is refused at once, as each function says.
 */
interface PluginHost {
    /** The hosting activity. Use it on the main thread only, and not after [Plugin.onDetach]. */
    val activity: Activity

    /**
     * Sends [event] on this plugin's channel. True when Rust had a listener and took it. False when
     * nobody listens, the plugin is detached or [payload] is over [Plugin.maxMessage].
     *
     * [payload] is always overwritten with zeros before this returns. Pass a copy if you still need
     * it. An event that Rust took is lost when the listener leaves before the next delivery.
     */
    fun emit(event: Int, payload: ByteArray): Boolean

    /**
     * Asks for the runtime [permission]. [result] runs on the main thread, with true at once when
     * it is granted already, and with false when the user declined or closed the dialog, or when
     * too many requests are pending. Never runs after [Plugin.onDetach].
     */
    fun requestPermission(permission: String, result: (granted: Boolean) -> Unit)

    /**
     * The [PermissionState] of [permission] now, without asking. Never [PermissionState.BLOCKED],
     * since Android does not tell that apart from a permission that was never asked for.
     */
    fun permissionState(permission: String): Int

    /**
     * Asks for the runtime [permission] when needed. [result] runs once on the main thread with a
     * [PermissionState]. No dialog is shown when it is granted already or missing in the manifest.
     * [PermissionState.DENIED] when too many requests are pending. Never runs after
     * [Plugin.onDetach].
     *
     * Android does not report [PermissionState.BLOCKED] itself. It is derived from
     * `shouldShowRequestPermissionRationale` and a private list of the permissions refused here
     * before, and has limits:
     * - A permission that the user blocked in the system settings, or refused through
     *   [requestPermission], reads `DENIED` for one more request.
     * - A dialog that the user closes without an answer counts as refused, so a second one reads
     *   `BLOCKED`.
     */
    fun requestPermissionState(permission: String, result: (state: Int) -> Unit)

    /**
     * Starts [intent] for a result. [result] runs on the main thread. When too many requests are
     * pending or no app handles [intent] it gets `Activity.RESULT_CANCELED` and no data. Never runs
     * after [Plugin.onDetach].
     */
    fun startForResult(intent: Intent, result: (resultCode: Int, data: Intent?) -> Unit)

    /**
     * Runs [block] on the `plugin-control` thread after [delayMs] milliseconds, as a deadline for
     * work that the plugin cannot bound itself. A negative delay counts as 0. [block] must return
     * quickly, since the thread is shared with other plugins. What it throws is ignored.
     *
     * `cancel(false)` on the future drops the block. It is also dropped when the activity is
     * destroyed, and after that this returns a cancelled future.
     *
     * @throws java.util.concurrent.RejectedExecutionException when 1,024 blocks of this plugin
     *     already wait.
     */
    fun schedule(delayMs: Long, block: () -> Unit): Future<*>
}
