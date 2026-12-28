package dev.framebind.gallery

import dev.framebind.host.HostActivity
import dev.framebind.plugin.connectivity.ConnectivityPlugin
import dev.framebind.plugin.demo.DemoPlugin
import dev.framebind.plugin.filepicker.FilePickerPlugin
import dev.framebind.plugin.https.HttpsPlugin
import dev.framebind.plugin.liveupdate.LiveUpdatePlugin
import dev.framebind.plugin.notifications.NotificationsPlugin
import dev.framebind.plugin.securestore.SecureStorePlugin

/** The widget gallery. Its Rust side is `crates/framebind-gallery-android`. */
class MainActivity : HostActivity() {
    override val nativeLibrary = "framebind_gallery_android"

    // False unless the build has -Pframebind.allowScreenshots=true.
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS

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
 * Allows the test server's host in a build with `-Pframebind.labHttpsCa=<pem>`, and no host in any
 * other. The plugin then refuses every call.
 */
private fun httpsPlugin(): HttpsPlugin {
    val host = BuildConfig.LAB_HTTPS_HOST
    return if (host.isEmpty()) HttpsPlugin() else HttpsPlugin(setOf(host))
}
