import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The HTTPS plugin's Kotlin half, channel "framebind.https". The app's `framebind-app.properties`
// must allow INTERNET.
plugins {
    id("com.android.library")
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.https"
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
    artifactId = "plugin-https"
    pom {
        name.set("Framebind HTTPS plugin")
        description.set(
            "The HTTPS plugin of Framebind, a Rust UI framework drawn on the GPU: the" +
                " Android half that sends an app's HTTPS requests to its allowed hosts over" +
                " the platform's TLS stack, for the crate framebind-plugin-https.",
        )
    }
}

apply(from = "../../../android/gradle/release-publication.gradle.kts")

apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // `api`: an app that lists HttpsPlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
