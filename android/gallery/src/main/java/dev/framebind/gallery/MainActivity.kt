package dev.framebind.gallery

import dev.framebind.host.HostActivity
import dev.framebind.plugin.connectivity.ConnectivityPlugin
import dev.framebind.plugin.demo.DemoPlugin
import dev.framebind.plugin.filepicker.FilePickerPlugin
import dev.framebind.plugin.https.HttpsPlugin
import dev.framebind.plugin.liveupdate.LiveUpdatePlugin
import dev.framebind.plugin.notifications.NotificationsPlugin
import dev.framebind.plugin.securestore.SecureStorePlugin

/** The widget gallery, hosted by [HostActivity]; its Rust side is `crates/framebind-gallery-android`. */
class MainActivity : HostActivity() {
    override val nativeLibrary = "framebind_gallery_android"

    // Screenshots stay blocked (FLAG_SECURE) unless a local test build opts in with
    // -Pframebind.allowScreenshots=true (see app/build.gradle.kts).
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS

    // The gallery's Plugins page drives the demo plugin, the Live Updates plugin, the HTTPS
    // plugin, in its Platform cards the connectivity and file picker plugins, and the notifications
    // and secure store plugins.
    override val plugins = listOf(
        DemoPlugin(),
        LiveUpdatePlugin(),
        httpsPlugin(),
        ConnectivityPlugin(),
        FilePickerPlugin(),
        NotificationsPlugin(),
        SecureStorePlugin(),
    )
}

/**
 * The HTTPS plugin. A build made with `-Pframebind.labHttpsCa=<pem>` allows the measure server's
 * host, which it also trusts (build.gradle.kts). Any other build has no allowed host: the
 * manifest form with no meta-data line answers every call with code 6, the refusal.
 */
private fun httpsPlugin(): HttpsPlugin {
    val host = BuildConfig.LAB_HTTPS_HOST
    return if (host.isEmpty()) HttpsPlugin() else HttpsPlugin(setOf(host))
}
