plugins {
    // The version of every Framebind part (see Cargo.toml in the app's folder). The plugin brings
    // the Android Gradle plugin, so `:app` applies its Android plugins with no version.
    id("dev.framebind.app") version "{{version}}" apply false
}
