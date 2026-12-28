import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The secure store plugin's Kotlin half, channel "framebind.secure_store". No permission: the
// Keystore and the app's own folders need none.
plugins {
    id("com.android.library")
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.plugin.securestore"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        // The test app of scripts/lab-secure-store.sh. It uses plain Instrumentation, so no
        // dependency.
        testInstrumentationRunner = "dev.framebind.plugin.securestore.StoreLabInstrumentation"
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
    artifactId = "plugin-secure-store"
    pom {
        name.set("Framebind secure store plugin")
        description.set(
            "The secure store plugin of Framebind, a Rust UI framework drawn on the GPU: the" +
                " Android half that keeps an app's small secrets in files encrypted under a key" +
                " of the Android Keystore, for the crate framebind-plugin-secure-store.",
        )
    }
}

apply(from = "../../../android/gradle/release-publication.gradle.kts")

apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // `api`: an app that lists SecureStorePlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
