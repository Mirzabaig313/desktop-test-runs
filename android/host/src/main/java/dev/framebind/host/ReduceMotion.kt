package dev.framebind.host

import android.content.Context
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings

/**
 * Whether the user turned animations off (`Env::reduce_motion` in Rust): the platform's animator
 * duration scale is 0, which is what "Remove animations" in the accessibility settings sets.
 * Android offers the setting through `Settings.Global` only, so it is read here and handed to
 * Rust. It needs no permission. UI thread only.
 */
object ReduceMotion {
    /** The decision itself: a scale of exactly 0 is "off"; any other value leaves motion on. */
    fun fromScale(scale: Float): Boolean = scale == 0f

    /** Reads the setting now; a missing setting is the platform's default scale of 1. */
    fun read(context: Context): Boolean = fromScale(
        Settings.Global.getFloat(
            context.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f,
        ),
    )

    /**
     * Registers [onChange] for changes of the setting, on the main thread. Returns the observer
     * to pass to [unregister].
     */
    fun register(context: Context, onChange: () -> Unit): ContentObserver {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = onChange()
        }
        context.contentResolver.registerContentObserver(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer,
        )
        return observer
    }

    fun unregister(context: Context, observer: ContentObserver) {
        context.contentResolver.unregisterContentObserver(observer)
    }
}
