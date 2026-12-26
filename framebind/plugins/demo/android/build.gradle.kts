import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The demo plugin's native half (package dev.framebind.plugin.demo, channel "framebind.demo"); its Rust half is
// the `framebind-plugin-demo` crate beside it. An app adds this module and lists DemoPlugin() in its
// HostActivity's `plugins`.
plugins {
    id("com.android.library")
}

android {
    namespace = "dev.framebind.plugin.demo"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

// BatteryPluginGuideTest checks that the plugin guide quotes BatteryPlugin.kt word for word;
// declared as an input, a guide-only change runs the unit tests again instead of leaving them up to
// date (approved by the maintainer, 2026-12-06). NoLoggingSourceTest reads the module's main
// sources: declared as an input, an edit of those files runs the unit tests again instead of
// leaving them up to date (approved by the maintainer, 2026-12-20).
tasks.withType<Test>().configureEach {
    inputs.file(layout.projectDirectory.file("../../../docs/guides/writing-a-plugin.md"))
        .withPropertyName("pluginGuide")
        .withPathSensitivity(PathSensitivity.NAME_ONLY)
    inputs.dir(layout.projectDirectory.dir("src/main"))
        .withPropertyName("mainSources")
        .withPathSensitivity(PathSensitivity.RELATIVE)
}

dependencies {
    // Plugin, PluginCall, PluginHost and the message codec. `api`: an app that lists DemoPlugin
    // sees it as a dev.framebind.host.plugin.Plugin.
    api(project(":host"))

    // JVM unit tests of this module's plugin code, built with :host's test fixtures
    // (PluginTesting, TestPluginHost), which exist only for tests and never ship.
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
