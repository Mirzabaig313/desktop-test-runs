import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The Live Updates plugin's Kotlin half (package dev.framebind.plugin.liveupdate, channel
// "framebind.live_update"); its Rust half is the `framebind-plugin-live-update` crate beside it.
// An app adds this module and lists LiveUpdatePlugin() in its HostActivity's `plugins`. The
// module's manifest declares POST_NOTIFICATIONS and POST_PROMOTED_NOTIFICATIONS, which the app's
// `framebind-app.properties` must allow.
plugins {
    id("com.android.library")
}

android {
    namespace = "dev.framebind.plugin.liveupdate"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

// The JVM tests read the plugin's shared wire vectors (`plugins/live-update/wire-vectors.txt`,
// which the Rust half's tests read too) from the path this script gives them.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// NoColorSourceTest reads the Android code the JVM tests cannot run, and NoLoggingSourceTest
// scans it for logging calls. Declared as an input, an edit of those files runs the unit tests
// again instead of leaving them up to date.
tasks.withType<Test>().configureEach {
    inputs.dir(layout.projectDirectory.dir("src/main"))
        .withPropertyName("mainSources")
        .withPathSensitivity(PathSensitivity.RELATIVE)
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    // Plugin, PluginCall, PluginHost and the message codec. `api`: an app that lists
    // LiveUpdatePlugin sees it as a dev.framebind.host.plugin.Plugin.
    api(project(":host"))

    // JVM unit tests of this module's plugin code, built with :host's test fixtures
    // (PluginTesting, TestPluginHost), which exist only for tests and never ship.
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
