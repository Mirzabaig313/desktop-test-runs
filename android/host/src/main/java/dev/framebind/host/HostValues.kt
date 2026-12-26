package dev.framebind.host

import android.app.Activity
import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build

/**
 * What [HostActivity] hands to Rust in `nativeCreate` besides the font: the info array (the
 * app's folders, its version name and the device's texts, by slot) and the accent pair. Rust
 * checks each part and leaves out one it refuses (`framebind-android/src/host/values.rs`).
 * Nothing here is kept in a field: each value is read and handed on in the same call.
 */
internal object HostValues {
    // The info array's slots. Their Rust twins are in `framebind-android`'s `host/values.rs`
    // under the same names; `JniTwinsTest` and Rust's `info_slots_equal_their_kotlin_twins`
    // compare them.
    const val INFO_FILES = 0
    const val INFO_CACHE = 1
    const val INFO_NO_BACKUP = 2
    const val INFO_APP_VERSION = 3
    const val INFO_OS_VERSION = 4
    const val INFO_MAKER = 5
    const val INFO_MODEL = 6
    const val INFO_LENGTH = 7

    /** Where the values come from: the activity on a phone, a fake in the unit tests. */
    interface Source {
        val filesDir: String?
        val cacheDir: String?
        val noBackupDir: String?
        val versionName: String?
        val osVersion: String?
        val maker: String?
        val model: String?
    }

    /** The info array: each of [source]'s values in its slot, null where it is unknown. */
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
     * The light and dark colour resources the accent is read from at API level [sdk], or null
     * below Android 12, which has none. The same pair Material 3's `dynamicLightColorScheme`
     * and `dynamicDarkColorScheme` take for `primary` (material3 1.4.0): the system's primary
     * pair from 34, the accent palette's 600 and 200 tones from 31.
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

    /** [context]'s accent pair as ARGB colours, or null when the platform has none. */
    fun accent(context: Context): IntArray? {
        val resources = accentResources(Build.VERSION.SDK_INT) ?: return null
        return intArrayOf(context.getColor(resources[0]), context.getColor(resources[1]))
    }

    /**
     * Main thread, once, from [HostActivity.onCreate]: [RustBridge.nativeCreate] with
     * [fontPath] and the values of [activity] and its device, each read here and handed on in
     * the same call.
     */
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

    /**
     * Main thread, from [HostActivity]'s configuration step: [RustBridge.nativeSystemAccent]
     * with [context]'s accent pair. True when a frame is wanted.
     */
    fun syncAccent(host: Long, context: Context): Boolean {
        val accent = accent(context)
        return RustBridge.nativeSystemAccent(
            host,
            accent?.get(0) ?: 0,
            accent?.get(1) ?: 0,
            accent != null,
        )
    }

    /** The app's own package record, for its version name and code. */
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

    /**
     * The values of [activity] and of the device it runs on, each read when asked, and the
     * [versionName] [create] read from the package record. Made and dropped inside [create].
     */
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
