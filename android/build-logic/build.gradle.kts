import java.util.Properties

plugins {
    // Built into Gradle. The plugin is Java because no Kotlin build tool that reads Gradle
    // 9.9.0's API is in this project's toolchain.
    `java-gradle-plugin`
    // Publishes the plugin and its marker to the Gradle Plugin Portal (D-OSS-18), with sources
    // and javadoc JARs; it applies maven-publish. The one plugin this build takes from the portal.
    // The same two publications go to Maven Central. `signing` is not named here: this plugin would
    // then sign in every build, so publishing.gradle.kts applies it with -Pframebind.sign=true.
    id("com.gradle.plugin-publish") version "2.2.1"
}

java {
    // The JDK the project already requires (AGENTS.md "Toolchain"), as the Kotlin modules target.
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

tasks.withType<JavaCompile>().configureEach {
    // Every compiler warning fails the build, so a warning from AGP's Kotlin API used from Java
    // is either fixed or suppressed with a comment that says why.
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
}

dependencies {
    // The one place the framework names its AGP version. Every Gradle root loads this plugin
    // with `apply false` and names no AGP version, so the plugin and every module run on the
    // AGP it was compiled against.
    implementation("com.android.tools.build:gradle:9.5.1")
    // The plugin's tests (row R1 (b), 2026-11-18): JUnit for its classes, Gradle TestKit, which
    // ships with Gradle, for builds that apply the plugin to a project in a temporary folder.
    testImplementation("junit:junit:4.13.2")
    testImplementation(gradleTestKit())
}

// TestKit builds apply AGP, which needs the Android SDK's folder: ANDROID_HOME, else the
// `sdk.dir` of the gallery root's local.properties.
val androidSdkDir: Provider<String> = providers.environmentVariable("ANDROID_HOME").orElse(
    providers.fileContents(layout.projectDirectory.file("../local.properties")).asText.map { text ->
        Properties().apply { load(text.reader()) }.getProperty("sdk.dir") ?: ""
    },
)

/** Passes the SDK's folder to the tests as an input, so a change of folder reruns them. */
abstract class AndroidSdkArgument : CommandLineArgumentProvider {
    @get:Input
    abstract val sdkDir: Property<String>

    override fun asArguments(): List<String> = listOf("-Dframebind.test.androidSdk=" + sdkDir.get())
}

/** Passes files to the tests as system properties, read when the test task starts. */
abstract class PathArguments : CommandLineArgumentProvider {
    @get:Internal
    abstract val paths: MapProperty<String, FileSystemLocation>

    override fun asArguments(): List<String> =
        paths.get().map { (name, location) -> "-D$name=${location.asFile.path}" }
}

tasks.test {
    useJUnit()
    // Empty when neither source names a folder: the TestKit tests then fail, saying so.
    jvmArgumentProviders.add(
        objects.newInstance<AndroidSdkArgument>().apply { sdkDir.set(androidSdkDir.orElse("")) },
    )
    // PublishingScriptTest applies the shared release script to its fixtures.
    val publishingScript = layout.projectDirectory.file("../gradle/publishing.gradle.kts")
    inputs.files(publishingScript).withPropertyName("publishingScript")
        .withPathSensitivity(PathSensitivity.NONE)
    jvmArgumentProviders.add(
        objects.newInstance<PathArguments>().apply {
            paths.put("framebind.test.publishingScript", publishingScript)
        },
    )
}

gradlePlugin {
    // `website` and `vcsUrl` are set by ../gradle/publishing.gradle.kts.
    plugins {
        create("framebindApp") {
            id = "dev.framebind.app"
            implementationClass = "dev.framebind.gradle.FramebindAppPlugin"
            displayName = "Framebind app plugin"
            description = "Builds a Framebind app's Rust library for Android with cargo-ndk," +
                " packages it into the app, and checks the app's manifest, permissions," +
                " plugins and native library before the APK is built."
            tags.set(listOf("android", "rust", "ui", "framebind"))
        }
    }
}

publishing {
    publications.withType<MavenPublication>().configureEach {
        if (name == "pluginMaven") {
            // The maintainer's name for the plugin's JAR (2026-12-11); rootProject.name stays
            // `framebind-build-logic`, so the task paths and the includeBuild lines keep theirs.
            artifactId = "framebind-gradle-plugin"
            pom {
                name.set("Framebind app plugin")
                description.set(gradlePlugin.plugins.getByName("framebindApp").description)
            }
        }
    }
}

// One build folder per consuming root. Two roots (the gallery's and an app's) that compile a
// changed build-logic at the same moment otherwise write the same classes folder, and one of
// the two compiles fails on a class file the other is rewriting. The key is the folder the
// consuming build started in. A build of this folder on its own (`gradlew -p build-logic`) has
// no parent and keeps the default `build/`. Set before the script below, which reads it.
val consumingRootDir = gradle.parent?.startParameter?.currentDir
if (consumingRootDir != null) {
    val rootKey = Integer.toHexString(consumingRootDir.canonicalPath.hashCode())
    layout.buildDirectory.set(layout.projectDirectory.dir("build/by-root/$rootKey"))
}

// Group, version, the shared POM fields, the plugin's website and VCS URL, the file repositories
// `staging` and `unitTest`, and signing on the release route.
apply(from = "../gradle/publishing.gradle.kts")

/** Writes the Plugin Portal's metadata of each plugin, for PluginPublicationTest. */
abstract class WritePluginMetadata : DefaultTask() {
    @get:Input
    abstract val entries: MapProperty<String, String>

    @get:OutputFile
    abstract val output: RegularFileProperty

    @TaskAction
    fun write() {
        // One `key=value` line each, sorted, with no date line, so the file is the same each run.
        val lines = entries.get().toSortedMap().map { (key, value) -> "$key=$value" }
        output.get().asFile.writeText(lines.joinToString("\n", postfix = "\n"))
    }
}

val pluginMetadata = tasks.register<WritePluginMetadata>("writePluginMetadata") {
    val plugin = gradlePlugin.plugins.getByName("framebindApp")
    entries.put("id", plugin.id)
    entries.put("displayName", plugin.displayName)
    entries.put("description", plugin.description)
    entries.put("tags", plugin.tags.map { it.joinToString(",") })
    entries.put("website", gradlePlugin.website)
    entries.put("vcsUrl", gradlePlugin.vcsUrl)
    output.set(layout.buildDirectory.file("framebind/plugin-metadata.properties"))
}

tasks.test {
    // PluginPublicationTest reads the plugin's and the marker's POMs, the portal metadata, and the
    // files both publications write to the unit tests' repository.
    val publications = layout.buildDirectory.dir("publications")
    val pluginPom = publications.map { it.file("pluginMaven/pom-default.xml") }
    val markerPom = publications.map { it.file("framebindAppPluginMarkerMaven/pom-default.xml") }
    dependsOn(
        "generatePomFileForPluginMavenPublication",
        "generatePomFileForFramebindAppPluginMarkerMavenPublication",
        "publishAllPublicationsToUnitTestRepository",
    )
    val unitTestRepository = layout.buildDirectory.dir("unit-test-repo")
    // Without maven-metadata.xml, which holds the time of the publish: the tests would never be
    // up to date.
    inputs.files(fileTree(unitTestRepository) { exclude("**/maven-metadata.xml*") })
        .withPropertyName("unitTestRepository")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.files(pluginPom, markerPom).withPropertyName("pluginPoms")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.files(pluginMetadata).withPropertyName("pluginMetadata")
        .withPathSensitivity(PathSensitivity.NONE)
    jvmArgumentProviders.add(
        objects.newInstance<PathArguments>().apply {
            paths.put("framebind.test.pluginPom", pluginPom)
            paths.put("framebind.test.markerPom", markerPom)
            paths.put("framebind.test.pluginMetadata", pluginMetadata.flatMap { it.output })
            paths.put("framebind.test.unitTestRepository", unitTestRepository)
        },
    )
    systemProperty("framebind.test.version", project.version.toString())
}
