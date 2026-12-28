package dev.framebind.host.plugin

import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.os.Build

/** Decides what [PluginHost.permissionState] and [PluginHost.requestPermissionState] answer. */
internal class PermissionRules(
    private val platform: PluginPlatform,
    private val refusals: RefusalRecord,
) {
    /** Android never grants a runtime permission that the manifest does not request. */
    private val declared: Set<String> = platform.declaredPermissions()

    /** Any thread. Never `BLOCKED`. */
    fun check(permission: String): Int = when {
        permission !in declared -> PermissionState.NOT_DECLARED
        platform.isGranted(permission) -> PermissionState.GRANTED
        else -> PermissionState.DENIED
    }

    /** The answer that needs no dialog, or null. */
    fun answerWithoutAsking(permission: String): Int? = when (val state = check(permission)) {
        PermissionState.DENIED -> null
        PermissionState.GRANTED -> state.also { forget(permission) }
        else -> state
    }

    /** Read just before the dialog, for [answer]. */
    fun rationaleBefore(permission: String): Boolean = platform.showsRationale(permission)

    /**
     * The state after a request. [before] is [rationaleBefore]'s answer. A refusal reads `BLOCKED`
     * when Android offers no rationale any more and one was offered before, or the permission had
     * been refused earlier.
     */
    fun answer(permission: String, granted: Boolean, before: Boolean): Int {
        if (granted) {
            forget(permission)
            return PermissionState.GRANTED
        }
        val after = platform.showsRationale(permission)
        val recorded = refusals.holds(permission)
        val blocked = !after && (before || recorded)
        // Each change writes the preferences file.
        if (!recorded) refusals.add(permission)
        return if (blocked) PermissionState.BLOCKED else PermissionState.DENIED
    }

    private fun forget(permission: String) {
        if (refusals.holds(permission)) refusals.remove(permission)
    }
}

/** The permissions refused in this app, by name only. Main thread. */
internal interface RefusalRecord {
    fun holds(permission: String): Boolean

    fun add(permission: String)

    fun remove(permission: String)
}

/** Keeps the names in a private preferences file, which goes with the app's data. */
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
        const val FILE = "dev.framebind.host.permission_refusals"
    }
}

/** The permissions that [context]'s app requests in its merged manifest. */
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
