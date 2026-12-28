package dev.framebind.host

import android.app.Activity
import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build

/**
 * The folders, versions, device texts and accent colours that [HostActivity] hands to Rust. Rust
 * leaves out a value that it refuses.
 */
internal object HostValues {
    // The slots of the info array. Their twins in `framebind-android`'s `host/values.rs` have the
    // same names, and tests on both sides compare them.
    const val INFO_FILES = 0
    const val INFO_CACHE = 1
    const val INFO_NO_BACKUP = 2
    const val INFO_APP_VERSION = 3
    const val INFO_OS_VERSION = 4
    const val INFO_MAKER = 5
    const val INFO_MODEL = 6
    const val INFO_LENGTH = 7

    /** The activity on a phone, a fake in the unit tests. */
    interface Source {
        val filesDir: String?
        val cacheDir: String?
        val noBackupDir: String?
        val versionName: String?
        val osVersion: String?
        val maker: String?
        val model: String?
    }

    /** Each value in its slot, null where it is unknown. */
    fun info(source: Source): Array<String?> {
        val info = arrayOfNulls<String>(INFO_LENGTH)
        info[INFO_FILES] = source.filesDir
        info[INFO_CACHE] = source.cacheDir
        info[INFO_NO_BACKUP] = source.noBackupDir
        info[INFO_APP_VERSION] = source.versionName
        info[INFO_OS_VERSION] = source.osVersion
        info[INFO_MAKER] = source.maker
        info[INFO_MODEL] = source.model
        return info
    }

    /**
     * The light and dark accent at API level [sdk], null below Android 12. The same colours that
     * Material 3's dynamic schemes use for `primary`.
     */
    fun accentResources(sdk: Int): IntArray? = when {
        sdk >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE -> intArrayOf(
            android.R.color.system_primary_light,
            android.R.color.system_primary_dark,
        )
        sdk >= Build.VERSION_CODES.S -> intArrayOf(
            android.R.color.system_accent1_600,
            android.R.color.system_accent1_200,
        )
        else -> null
    }

    /** The accent pair as ARGB, or null when the platform has none. */
    fun accent(context: Context): IntArray? {
        val resources = accentResources(Build.VERSION.SDK_INT) ?: return null
        return intArrayOf(context.getColor(resources[0]), context.getColor(resources[1]))
    }

    fun create(activity: Activity, fontPath: String): Long {
        val packageInfo = packageInfo(activity)
        val accent = accent(activity)
        return RustBridge.nativeCreate(
            fontPath,
            info(ActivitySource(activity, packageInfo.versionName)),
            packageInfo.longVersionCode,
            Build.VERSION.SDK_INT,
            accent?.get(0) ?: 0,
            accent?.get(1) ?: 0,
            accent != null,
        )
    }

    /** Sends the accent to Rust. True when a frame is wanted. */
    fun syncAccent(host: Long, context: Context): Boolean {
        val accent = accent(context)
        return RustBridge.nativeSystemAccent(
            host,
            accent?.get(0) ?: 0,
            accent?.get(1) ?: 0,
            accent != null,
        )
    }

    fun packageInfo(activity: Activity): PackageInfo =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.packageManager.getPackageInfo(
                activity.packageName,
                PackageManager.PackageInfoFlags.of(0),
            )
        } else {
            @Suppress("DEPRECATION")
            activity.packageManager.getPackageInfo(activity.packageName, 0)
        }

    class ActivitySource(
        private val activity: Activity,
        override val versionName: String?,
    ) : Source {
        override val filesDir: String? get() = activity.filesDir?.absolutePath
        override val cacheDir: String? get() = activity.cacheDir?.absolutePath
        override val noBackupDir: String? get() = activity.noBackupFilesDir?.absolutePath
        override val osVersion: String? get() = Build.VERSION.RELEASE
        override val maker: String? get() = Build.MANUFACTURER
        override val model: String? get() = Build.MODEL
    }
}
