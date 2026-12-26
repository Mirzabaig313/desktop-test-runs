package dev.framebind.composetwin

/**
 * The notification's small icon id, read once on first use and then kept, as the Live Updates
 * plugin keeps its own: [named] is the manifest entry the plugin reads (0 when the app names
 * none), which costs a package-manager binder call, and a show builds the notification, and a
 * public version of it, each time. A read that throws is not kept. Any thread.
 */
class SmallIcon(private val named: () -> Int, private val fallback: Int) {
    /** The app's icon, or the page's own when the app names none. */
    val id: Int by lazy {
        val app = named()
        if (app != 0) app else fallback
    }
}
