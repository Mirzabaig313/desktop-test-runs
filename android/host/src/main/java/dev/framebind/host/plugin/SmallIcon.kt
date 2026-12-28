package dev.framebind.host.plugin

/**
 * The id of a notification's small icon. [named] is what the app's manifest names, or 0. It takes a
 * binder call, so the answer is kept, but not when it throws.
 */
internal class SmallIcon(private val named: () -> Int, private val fallback: Int) {
    val id: Int by lazy {
        val app = named()
        if (app != 0) app else fallback
    }
}
