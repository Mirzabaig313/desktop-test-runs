import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The Live Updates plugin's Kotlin half, channel "framebind.live_update". The app's
// `framebind-app.properties` must allow POST_NOTIFICATIONS and POST_PROMOTED_NOTIFICATIONS.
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

// The wire vectors are shared with the Rust half's tests.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// Tests read the main sources as text, so editing one runs them again.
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
    // `api`: an app that lists LiveUpdatePlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
