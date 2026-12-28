import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The notifications plugin's Kotlin half, channel "framebind.notifications". The app's
// `framebind-app.properties` must allow POST_NOTIFICATIONS.
plugins {
    id("com.android.library")
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.notifications"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        // The test app of scripts/lab-notifications.sh. It uses plain Instrumentation, so no
        // dependency.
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

// The wire vectors are shared with the Rust half's tests.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// Tests read the sources and manifest as text, so editing one runs them again.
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

apply(from = "../../../android/gradle/release-publication.gradle.kts")

apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // `api`: an app that lists NotificationsPlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")

    androidTestImplementation(testFixtures(project(":host")))
    androidTestImplementation(project(":plugin-live-update"))
}
