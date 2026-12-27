package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.concurrent.Future

/**
 * What the bridge gives a plugin, in [Plugin.onAttach]. The plugin never touches `RustBridge`.
 *
 * [requestPermission], [requestPermissionState] and [startForResult] use request codes 0x7000
 * to 0xFFFF, which belong to the bridge: a plugin must not call `requestPermissions` or
 * `startActivityForResult` on [activity] itself with a code in that range. One code per pending
 * request, so at most 36,864 are pending at once; past that a request is answered at once (see
 * each method). A request whose result never comes keeps its code until the activity is
 * destroyed.
 */
interface PluginHost {
    /** The hosting activity. Use it on the main thread only, and not after [Plugin.onDetach]. */
    val activity: Activity

    /**
     * Any thread. Event [event] on this plugin's channel. Dropped while Rust is not listening
     * (outside [Plugin.onListen] .. [Plugin.onUnlisten]), after [Plugin.onDetach], and when
     * over [Plugin.maxMessage]. Rust copies [payload]; the bridge never keeps it, and
     * zero-fills it before this returns, for every plugin and whether it was sent or dropped:
     * pass a copy if you still need the bytes.
     *
     * True when Rust had a listener and took the event, false when it was dropped: a plugin that
     * must lose none keeps it then, for the next [Plugin.onListen]. The one listener can still
     * leave before the app's next delivery, and the event goes with it.
     */
    fun emit(event: Int, payload: ByteArray): Boolean

    /**
     * Any thread. Asks for runtime [permission] (granted at once when it already is); [result]
     * runs on the main thread, with false when the user declined or the request was dismissed.
     * Never runs after [Plugin.onDetach]. While every request code is pending (36,864 requests
     * of all plugins, this, [requestPermissionState] and [startForResult] together,
     * `MAX_PENDING_REQUESTS`), [result] runs at once with false and nothing is asked.
     */
    fun requestPermission(permission: String, result: (granted: Boolean) -> Unit)

    /**
     * Any thread. The state of runtime [permission] now, without asking: a [PermissionState]
     * code. [PermissionState.NOT_DECLARED] when the app's merged manifest does not request it
     * (read once as the bridge starts), else [PermissionState.GRANTED] or
     * [PermissionState.DENIED]. Never [PermissionState.BLOCKED]: Android does not tell a
     * permission never asked for from one refused for good without a request, so only
     * [requestPermissionState] answers it. It still answers after [Plugin.onDetach], from the
     * grants the app holds then.
     */
    fun permissionState(permission: String): Int

    /**
     * Any thread. Asks for runtime [permission] when it is needed; [result] runs once on the
     * main thread with a [PermissionState] code: [PermissionState.NOT_DECLARED] without asking
     * when the merged manifest does not request it, [PermissionState.GRANTED] at once when it
     * is granted, otherwise the system's dialog, then `GRANTED`, `DENIED` or `BLOCKED`.
     *
     * The `BLOCKED` rule reads `shouldShowRequestPermissionRationale` before and after the
     * request. A refusal reads [PermissionState.BLOCKED] when the rationale reads false after
     * it and either read true before it (a second refusal) or the host's record holds an
     * earlier refusal of [permission]; any other refusal reads [PermissionState.DENIED], a
     * dialog dismissed on the first ask and an interrupted request among them. The record is
     * one entry per refused permission name in a private preferences file of the host (names
     * only, gone with an uninstall), so a permission blocked before a restart reads `BLOCKED`
     * at its next request; a grant clears its entry.
     *
     * The limit: a permission the user blocked in the system settings, and never refused
     * through this method (a refusal through [requestPermission] is not recorded), reads
     * `DENIED` until one request answers it, and that request, which shows no dialog, reads
     * `DENIED` too. A grant seen only through [permissionState] leaves an earlier refusal in
     * the record, so after a later revoke in the system settings a dismissed dialog reads
     * `BLOCKED`. The Rust doc of `PermissionState::Blocked` states the same limit.
     *
     * Never runs after [Plugin.onDetach]. While every request code is pending (see
     * [requestPermission]), [result] runs at once with `DENIED` and nothing is asked.
     */
    fun requestPermissionState(permission: String, result: (state: Int) -> Unit)

    /**
     * Any thread. Starts [intent] for a result; [result] runs on the main thread with the
     * result code and data. Never runs after [Plugin.onDetach]. While every request code is
     * pending (see [requestPermission]), [result] runs at once with `Activity.RESULT_CANCELED`
     * and no data, and [intent] is not started.
     */
    fun startForResult(intent: Intent, result: (resultCode: Int, data: Intent?) -> Unit)

    /**
     * Any thread. Runs [block] once on the bridge's `plugin-control` thread after [delayMs]
     * milliseconds (a negative delay runs as 0): a deadline for work the plugin cannot bound
     * itself, such as a network connect. [block] shares that thread with every background
     * plugin's [Plugin.onCancel], [Plugin.onListen] and [Plugin.onUnlisten], so it must return
     * promptly; a main-thread plugin posts to the main thread itself if it needs to. A throw from
     * [block] is ignored, like a hook's.
     *
     * `cancel(false)` on the returned future drops the block if it has not run. The block is
     * dropped when the activity is destroyed: one that has not started by then never runs.
     * Called after that, this returns a future that is already cancelled.
     *
     * A plugin has at most 1,024 blocks waiting (`MAX_SCHEDULED_BLOCKS`): scheduled, not yet
     * started and not cancelled. With that many waiting, this throws
     * `java.util.concurrent.RejectedExecutionException` and schedules nothing; the blocks
     * already waiting are kept. A block stops counting as it starts, so one block may schedule
     * the next.
     */
    fun schedule(delayMs: Long, block: () -> Unit): Future<*>
}
