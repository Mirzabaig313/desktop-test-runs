import java.util.Properties

plugins {
    `java-gradle-plugin`
    // Applies maven-publish. `signing` is not named here, since this plugin would then sign in
    // every build. publishing.gradle.kts applies it when asked.
    id("com.gradle.plugin-publish") version "2.2.1"
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

tasks.withType<JavaCompile>().configureEach {
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
}

dependencies {
    // The only place that names the version of the Android plugin.
    implementation("com.android.tools.build:gradle:9.5.1")
    testImplementation("junit:junit:4.13.2")
    testImplementation(gradleTestKit())
}

// Tests that run Gradle builds need the Android SDK: ANDROID_HOME, or `sdk.dir` in
// local.properties.
val androidSdkDir: Provider<String> = providers.environmentVariable("ANDROID_HOME").orElse(
    providers.fileContents(layout.projectDirectory.file("../local.properties")).asText.map { text ->
        Properties().apply { load(text.reader()) }.getProperty("sdk.dir") ?: ""
    },
)

/** Passes the SDK's folder to the tests. */
abstract class AndroidSdkArgument : CommandLineArgumentProvider {
    @get:Input
    abstract val sdkDir: Property<String>

    override fun asArguments(): List<String> = listOf("-Dframebind.test.androidSdk=" + sdkDir.get())
}

/** Passes files to the tests as system properties. */
abstract class PathArguments : CommandLineArgumentProvider {
    @get:Internal
    abstract val paths: MapProperty<String, FileSystemLocation>

    override fun asArguments(): List<String> =
        paths.get().map { (name, location) -> "-D$name=${location.asFile.path}" }
}

tasks.test {
    useJUnit()
    // Without a folder the tests that need it fail and say so.
    jvmArgumentProviders.add(
        objects.newInstance<AndroidSdkArgument>().apply { sdkDir.set(androidSdkDir.orElse("")) },
    )
    // PublishingScriptTest applies this script to its own projects.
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
    // publishing.gradle.kts sets `website` and `vcsUrl`.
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
            artifactId = "framebind-gradle-plugin"
            pom {
                name.set("Framebind app plugin")
                description.set(gradlePlugin.plugins.getByName("framebindApp").description)
            }
        }
    }
}

// One build folder for each Gradle build that includes this one. Two that compile it at the same
// time would otherwise overwrite each other's class files. Set before the script below, which reads
// it.
val consumingRootDir = gradle.parent?.startParameter?.currentDir
if (consumingRootDir != null) {
    val rootKey = Integer.toHexString(consumingRootDir.canonicalPath.hashCode())
    layout.buildDirectory.set(layout.projectDirectory.dir("build/by-root/$rootKey"))
}

apply(from = "../gradle/publishing.gradle.kts")

/** Writes the Plugin Portal's metadata, for PluginPublicationTest. */
abstract class WritePluginMetadata : DefaultTask() {
    @get:Input
    abstract val entries: MapProperty<String, String>

    @get:OutputFile
    abstract val output: RegularFileProperty

    @TaskAction
    fun write() {
        // Sorted and without a date, so that the file is the same in each run.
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
    // For PluginPublicationTest.
    val publications = layout.buildDirectory.dir("publications")
    val pluginPom = publications.map { it.file("pluginMaven/pom-default.xml") }
    val markerPom = publications.map { it.file("framebindAppPluginMarkerMaven/pom-default.xml") }
    dependsOn(
        "generatePomFileForPluginMavenPublication",
        "generatePomFileForFramebindAppPluginMarkerMavenPublication",
        "publishAllPublicationsToUnitTestRepository",
    )
    val unitTestRepository = layout.buildDirectory.dir("unit-test-repo")
    // maven-metadata.xml holds the time of the publish, so the tests would never be up to date.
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
