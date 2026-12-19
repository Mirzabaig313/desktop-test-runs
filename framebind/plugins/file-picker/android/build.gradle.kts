import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The file picker plugin's Kotlin half (package dev.framebind.plugin.filepicker, channel
// "framebind.file_picker"); its Rust half is the `framebind-plugin-file-picker` crate beside it.
// An app adds this module and lists FilePickerPlugin() in its HostActivity's `plugins`. The
// module's manifest declares no permission: the system's document picker grants the app access to
// the one document the user picks.
plugins {
    id("com.android.library")
    // Published to Maven Central as dev.framebind:plugin-file-picker: the publication below, and
    // signing with the maintainer's own key, read by publishing.gradle.kts.
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.filepicker"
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

// The JVM tests read the plugin's shared wire vectors (`plugins/file-picker/wire-vectors.txt`,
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
    artifactId = "plugin-file-picker"
    pom {
        name.set("Framebind file picker plugin")
        description.set(
            "The file picker plugin of Framebind, a Rust UI framework drawn on the GPU: the" +
                " Android half that shows the system's document picker and reads the one file" +
                " the user picks, for the crate framebind-plugin-file-picker.",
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
    // FilePickerPlugin sees it as a dev.framebind.host.plugin.Plugin.
    api(project(":host"))

    // JVM unit tests of this module's plugin code, built with :host's test fixtures
    // (PluginTesting, TestPluginHost), which exist only for tests and never ship.
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
