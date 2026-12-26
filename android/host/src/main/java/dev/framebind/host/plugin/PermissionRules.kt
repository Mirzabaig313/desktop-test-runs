package dev.framebind.host.plugin

import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.os.Build

/**
 * The reads behind [PluginHost.permissionState] and [PluginHost.requestPermissionState]: the
 * declared check, the grant, and the `BLOCKED` rule over the rationale and the [RefusalRecord].
 * The bridge makes one per activity, on the main thread, which reads the declared set once.
 */
internal class PermissionRules(
    private val platform: PluginPlatform,
    private val refusals: RefusalRecord,
) {
    /**
     * The permissions the app's merged manifest requests. Android grants no runtime permission
     * the manifest does not request ("These permissions must be requested in your manifest",
     * `Activity.requestPermissions`), so one outside it is a build mistake.
     */
    private val declared: Set<String> = platform.declaredPermissions()

    /** Any thread. `NOT_DECLARED`, `GRANTED` or `DENIED`; never `BLOCKED`. */
    fun check(permission: String): Int = when {
        permission !in declared -> PermissionState.NOT_DECLARED
        platform.isGranted(permission) -> PermissionState.GRANTED
        else -> PermissionState.DENIED
    }

    /**
     * Main thread, before a request: the answer that needs no dialog (`NOT_DECLARED`, or
     * `GRANTED`, which clears the record), or null when the dialog is needed.
     */
    fun answerWithoutAsking(permission: String): Int? = when (val state = check(permission)) {
        PermissionState.DENIED -> null
        PermissionState.GRANTED -> state.also { forget(permission) }
        else -> state
    }

    /** Main thread, just before the dialog: the rationale the `BLOCKED` rule reads first. */
    fun rationaleBefore(permission: String): Boolean = platform.showsRationale(permission)

    /**
     * Main thread, on the request's result. A grant clears the record: the refusal it held
     * was undone. A refusal is recorded, and reads `BLOCKED` when the rationale reads false
     * after it and either read true before it (a second refusal) or the record held an earlier
     * refusal; any other refusal reads `DENIED`. A dialog dismissed on the first ask and an
     * interrupted request leave the rationale false before and after, with no record, so they
     * read `DENIED`.
     */
    fun answer(permission: String, granted: Boolean, before: Boolean): Int {
        if (granted) {
            forget(permission)
            return PermissionState.GRANTED
        }
        val after = platform.showsRationale(permission)
        val recorded = refusals.holds(permission)
        val blocked = !after && (before || recorded)
        // Each change is a preferences write: none when the record already says so.
        if (!recorded) refusals.add(permission)
        return if (blocked) PermissionState.BLOCKED else PermissionState.DENIED
    }

    /** Takes [permission] out of the record, writing nothing when it is not there. */
    private fun forget(permission: String) {
        if (refusals.holds(permission)) refusals.remove(permission)
    }
}

/**
 * The host's record of the runtime permissions refused in this app: permission names only,
 * never a state, a time or anything a plugin sent. Main thread.
 */
internal interface RefusalRecord {
    fun holds(permission: String): Boolean

    fun add(permission: String)

    fun remove(permission: String)
}

/**
 * [RefusalRecord] in one private preferences file of the host ([FILE], `MODE_PRIVATE`): one
 * entry per refused permission name, its value always `true`. It is gone with an uninstall or
 * the app's data, and is not in a backup while the app disallows backups (the build's manifest
 * check requires that). The file is opened at the first use, from [context].
 */
internal class PreferencesRefusalRecord(private val context: () -> Context) : RefusalRecord {
    private val preferences: SharedPreferences by lazy {
        context().getSharedPreferences(FILE, Context.MODE_PRIVATE)
    }

    override fun holds(permission: String) = preferences.contains(permission)

    override fun add(permission: String) {
        preferences.edit().putBoolean(permission, true).apply()
    }

    override fun remove(permission: String) {
        preferences.edit().remove(permission).apply()
    }

    companion object {
        /** The preferences file's name. */
        const val FILE = "dev.framebind.host.permission_refusals"
    }
}

/**
 * Main thread, once per activity, from [PluginPlatform.declaredPermissions]. The permissions
 * [context]'s app requests in its merged manifest (`GET_PERMISSIONS`). Empty when the package
 * manager does not know the app's own package, so every permission then reads `NOT_DECLARED`.
 */
internal fun requestedPermissions(context: Context): Set<String> {
    val manager = context.packageManager
    val info = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val flags = PackageManager.PackageInfoFlags.of(PackageManager.GET_PERMISSIONS.toLong())
            manager.getPackageInfo(context.packageName, flags)
        } else {
            @Suppress("DEPRECATION")
            manager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
        }
    } catch (e: PackageManager.NameNotFoundException) {
        return emptySet()
    }
    return info.requestedPermissions?.toSet() ?: emptySet()
}
