package {{id}}

import dev.framebind.host.HostActivity

/** The app, hosted by [HostActivity]; its Rust side is `crates/{{crate}}-android`. */
class MainActivity : HostActivity() {
    override val nativeLibrary = "{{library}}"

    // Screenshots stay blocked (FLAG_SECURE) unless a local debug build opts in with
    // -Pframebind.allowScreenshots=true; a release build refuses that (app.allow-screenshots).
    override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS

    override val plugins = framebindPlugins()
}
