package {{id}}

import dev.framebind.host.HostActivity

/** The app's activity. Its Rust code is in `crates/{{crate}}-android`. */
class MainActivity : HostActivity() {
    override val nativeLibrary = "{{library}}"

    // Blocks screenshots and screen recording, except in a debug build that was made with
    // framebind build --allow-screenshots.
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS

    override val plugins = framebindPlugins()
}
