import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The Android host that every Framebind app depends on.
plugins {
    id("com.android.library")
    `maven-publish`
    signing
}

android {
    namespace = "dev.framebind.host"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        // The Rust library binds to RustBridge by name, so R8 has to keep it.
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
 * Copies the codec vectors, which Rust's tests read too, into a folder of their own. Otherwise all
 * of `plugins/` would become a test resource.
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

// JniTwinsTest reads these Rust sources.
tasks.withType<Test>().configureEach {
    val crates = listOf("framebind-android", "framebind-core", "framebind-host", "framebind-text")
    for (crate in crates) {
        inputs.dir(layout.projectDirectory.dir("../../crates/$crate/src"))
            .withPropertyName("rustSources-$crate")
            .withPathSensitivity(PathSensitivity.RELATIVE)
    }
    // ClipClearPolicyTest reads the manifest.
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

apply(from = "../gradle/release-publication.gradle.kts")

// After release-publication.gradle.kts, maven-publish and signing.
apply(from = "../gradle/publishing.gradle.kts")

dependencies {
    testImplementation("junit:junit:4.13.2")
}
