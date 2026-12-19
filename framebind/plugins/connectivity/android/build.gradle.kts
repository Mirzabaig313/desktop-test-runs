import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The connectivity plugin's Kotlin half (package dev.framebind.plugin.connectivity, channel
// "framebind.connectivity"); its Rust half is the `framebind-plugin-connectivity` crate beside it.
// An app adds this module and lists ConnectivityPlugin() in its HostActivity's `plugins`. The
// module's manifest declares ACCESS_NETWORK_STATE, which the app's `framebind-app.properties` must
// allow.
plugins {
    id("com.android.library")
    // Published to Maven Central as dev.framebind:plugin-connectivity: the publication below, and
    // signing with the maintainer's own key, read by publishing.gradle.kts.
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.connectivity"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
        }
    }
}

// The JVM tests read the plugin's shared wire vectors (`plugins/connectivity/wire-vectors.txt`,
// which the Rust half's tests read too) from the path this script gives them.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// NoLoggingSourceTest reads the module's main sources. Declared as an input, an edit of those
// files runs the unit tests again instead of leaving them up to date.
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

publishing.publications.register<MavenPublication>("release") {
    artifactId = "plugin-connectivity"
    pom {
        name.set("Framebind connectivity plugin")
        description.set(
            "The connectivity plugin of Framebind, a Rust UI framework drawn on the GPU:" +
                " the Android half that reports whether the device is online, whether the" +
                " network is metered and its kind, for the crate framebind-plugin-connectivity.",
        )
    }
}

// The release component, the empty javadoc JAR, the file repositories `staging` and `unitTest`,
// and ReleasePublicationTest's inputs.
apply(from = "../../../android/gradle/release-publication.gradle.kts")

// Group, version, the shared POM fields and signing (after maven-publish and signing).
apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // Plugin, PluginCall, PluginHost and the message codec. `api`: an app that lists
    // ConnectivityPlugin sees it as a dev.framebind.host.plugin.Plugin.
    api(project(":host"))

    // JVM unit tests of this module's plugin code, built with :host's test fixtures
    // (PluginTesting, TestPluginHost), which exist only for tests and never ship.
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
