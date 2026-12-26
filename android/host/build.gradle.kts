import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The generic Android host (package dev.framebind.host): HostActivity, the JNI bridge, the content view,
// the keyboard connection and the clipboard. An app module depends on it, subclasses
// HostActivity and ships the native library that exports the bridge's functions.
plugins {
    id("com.android.library")
    // Published to Maven Central as dev.framebind:host (D-OSS-18): the publication below, and
    // signing with the maintainer's own key, read by ../gradle/publishing.gradle.kts.
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.host"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        // Kept in every app that minifies: the Rust library binds to RustBridge by name.
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testFixtures {
        enable = true
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
        }
    }
}

/**
 * Copies the plugin codec's shared vectors (`plugins/codec-vectors.txt`, which the Rust codec's
 * tests read too) into a folder of their own: the JVM tests get that one file as a resource,
 * not the rest of `plugins/`.
 */
abstract class CodecVectors : DefaultTask() {
    @get:InputFile
    abstract val vectors: RegularFileProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        vectors.get().asFile.copyTo(out.resolve("codec-vectors.txt"))
    }
}

val codecVectors = tasks.register<CodecVectors>("codecVectors") {
    vectors.set(layout.projectDirectory.file("../../plugins/codec-vectors.txt"))
    outputDir.set(layout.buildDirectory.dir("generated/codecVectors"))
}

androidComponents {
    onVariants { variant ->
        (variant as? com.android.build.api.variant.HasUnitTest)?.unitTest?.sources?.resources
            ?.addGeneratedSourceDirectory(codecVectors, CodecVectors::outputDir)
    }
}

// JniTwinsTest reads Rust sources to compare the codes and
// limits both sides of JNI share. Declared as inputs, a change on the Rust side alone runs the
// unit tests again instead of leaving them up to date (approved by the maintainer, 2026-11-23).
tasks.withType<Test>().configureEach {
    val crates = listOf("framebind-android", "framebind-core", "framebind-host", "framebind-text")
    for (crate in crates) {
        inputs.dir(layout.projectDirectory.dir("../../crates/$crate/src"))
            .withPropertyName("rustSources-$crate")
            .withPathSensitivity(PathSensitivity.RELATIVE)
    }
    // ClipClearPolicyTest reads the host's manifest (the receiver is not exported); a manifest-only
    // change otherwise leaves the unit tests up to date (approved by the maintainer, 2026-12-06).
    inputs.file(layout.projectDirectory.file("src/main/AndroidManifest.xml"))
        .withPropertyName("hostManifest")
        .withPathSensitivity(PathSensitivity.NAME_ONLY)
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

publishing.publications.register<MavenPublication>("release") {
    artifactId = "host"
    pom {
        name.set("Framebind host")
        description.set(
            "The Android host of Framebind, a Rust UI framework drawn on the GPU: the" +
                " activity, the JNI bridge, the content view, the keyboard connection" +
                " and the plugin bridge an app's Rust library runs in.",
        )
    }
}

// The release component, the empty javadoc JAR, the file repositories `staging` and `unitTest`,
// and ReleasePublicationTest's inputs.
apply(from = "../gradle/release-publication.gradle.kts")

// Group, version, the shared POM fields and signing (after maven-publish and signing).
apply(from = "../gradle/publishing.gradle.kts")

dependencies {
    // JVM unit tests of the plugin bridge and codec; they need no Android classes.
    testImplementation("junit:junit:4.13.2")
}
