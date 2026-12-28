package dev.framebind.host

import android.content.Context
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings

/**
 * Whether the user turned animations off. "Remove animations" in the accessibility settings sets
 * the platform's animator duration scale to 0. UI thread only.
 */
object ReduceMotion {
    /** Only a scale of exactly 0 is off. */
    fun fromScale(scale: Float): Boolean = scale == 0f

    /** A missing setting counts as the default scale of 1. */
    fun read(context: Context): Boolean = fromScale(
        Settings.Global.getFloat(
            context.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f,
        ),
    )

    /** Calls [onChange] on the main thread. Returns the observer for [unregister]. */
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
