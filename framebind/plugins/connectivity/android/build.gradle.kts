import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The connectivity plugin's Kotlin half, channel "framebind.connectivity". The app's
// `framebind-app.properties` must allow ACCESS_NETWORK_STATE.
plugins {
    id("com.android.library")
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

// The wire vectors are shared with the Rust half's tests.
apply(from = "../../../android/gradle/wire-vectors.gradle.kts")

// NoLoggingSourceTest reads the main sources, so editing one runs the tests again.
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

apply(from = "../../../android/gradle/release-publication.gradle.kts")

apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // `api`: an app that lists ConnectivityPlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
