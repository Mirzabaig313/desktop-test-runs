import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The notifications plugin's Kotlin half (package dev.framebind.plugin.notifications, channel
// "framebind.notifications"); its Rust half is the `framebind-plugin-notifications` crate beside
// it. An app adds this module and lists NotificationsPlugin() in its HostActivity's `plugins`. The
// module's manifest declares POST_NOTIFICATIONS, which the app's `framebind-app.properties` must
// allow, and a receiver and an activity that are not exported.
plugins {
    id("com.android.library")
    // Published to Maven Central as dev.framebind:plugin-notifications: the publication below, and
    // signing with the maintainer's own key, read by publishing.gradle.kts.
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.notifications"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        // The test app of scripts/lab-notifications.sh, written against the platform's own
        // Instrumentation, so it adds no dependency. A unit test never builds it.
        testInstrumentationRunner =
            "dev.framebind.plugin.notifications.NoticeLabInstrumentation"
    }

    testOptions {
        targetSdk = 36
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

// The JVM tests read the plugin's shared wire vectors (`plugins/notifications/wire-vectors.txt`,
// which the Rust half's tests read too) from the path this script gives them.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// The source tests read the module's main sources and its manifest. Declared as an input, an edit
// of those files runs the unit tests again instead of leaving them up to date.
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
    artifactId = "plugin-notifications"
    pom {
        name.set("Framebind notifications plugin")
        description.set(
            "The notifications plugin of Framebind, a Rust UI framework drawn on the GPU: the" +
                " Android half that posts, schedules and removes an app's notifications and" +
                " tells which one was tapped, for the crate framebind-plugin-notifications.",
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
    // NotificationsPlugin sees it as a dev.framebind.host.plugin.Plugin.
    api(project(":host"))

    // JVM unit tests of this module's plugin code, built with :host's test fixtures
    // (PluginTesting, TestPluginHost), which exist only for tests and never ship.
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")

    // The test app runs the calls as the bridge does (PluginTesting), with a live update beside a
    // notification in the rows that need both.
    androidTestImplementation(testFixtures(project(":host")))
    androidTestImplementation(project(":plugin-live-update"))
}
