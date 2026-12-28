import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The file picker plugin's Kotlin half, channel "framebind.file_picker". No permission: the
// system's picker grants access to the one document picked.
plugins {
    id("com.android.library")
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

apply(from = "../../../android/gradle/release-publication.gradle.kts")

apply(from = "../../../android/gradle/publishing.gradle.kts")

dependencies {
    // `api`: an app that lists FilePickerPlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
