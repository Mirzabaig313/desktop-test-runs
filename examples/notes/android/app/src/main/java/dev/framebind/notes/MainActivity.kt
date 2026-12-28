package dev.framebind.notes

import dev.framebind.host.HostActivity
import dev.framebind.plugin.securestore.SecureStorePlugin

/** The app's activity. Its Rust code is in `crates/notes-android`. */
class MainActivity : HostActivity() {
    override val nativeLibrary = "framebind_notes_example_android"

    // Blocks screenshots and screen recording, except in a debug build that was made with
    // --allow-screenshots.
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS

    override val plugins = listOf(SecureStorePlugin())
}
