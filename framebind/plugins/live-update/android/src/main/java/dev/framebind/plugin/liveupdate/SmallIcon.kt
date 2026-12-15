package dev.framebind.plugin.liveupdate

/**
 * The notification's small icon id, read once on first use and then kept: [named] is the app's
 * manifest entry (0 when it names none), which costs a package-manager binder call, and a show
 * builds the notification, and a public version of it, each time. A read that throws is not kept,
 * so the next build tries again. Any thread.
 */
internal class SmallIcon(private val named: () -> Int, private val fallback: Int) {
    /** The app's icon, or the plugin's own when the app names none. */
    val id: Int by lazy {
        val app = named()
        if (app != 0) app else fallback
    }
}
