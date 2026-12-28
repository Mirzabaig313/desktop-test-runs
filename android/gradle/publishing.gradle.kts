// What the published Gradle artifacts share: the group, the version, the POM fields that Maven
// Central asks for, two local file repositories and signing. Apply it after the publishing plugins.
// It publishes nothing by itself.

import org.gradle.plugin.devel.GradlePluginDevelopmentExtension
import org.gradle.plugins.signing.Sign
import org.gradle.plugins.signing.SigningExtension

/**
 * The repository's address in the POM and on the Plugin Portal. The Gradle property
 * `framebind.repositoryUrl` replaces it in a fork.
 */
val repositoryUrl: Provider<String> = providers.gradleProperty("framebind.repositoryUrl")
    .filter { it.isNotBlank() }
    .orElse("https://github.com/Framebind/Framebind")

/**
 * The root `Cargo.toml`: the nearest one above the project, whose depth differs from module to
 * module. Read through `providers.fileContents`, so that the configuration cache notices a change.
 */
fun findWorkspaceManifest(): RegularFile {
    val start = layout.projectDirectory.asFile
    for (folder in generateSequence(start.parentFile) { it.parentFile }) {
        val candidate = layout.projectDirectory.file(folder.resolve("Cargo.toml").path)
        if (providers.fileContents(candidate).asText.isPresent) return candidate
    }
    throw GradleException(
        start.path + ": no Cargo.toml in a folder above it, and the published version is read" +
            " from the Cargo workspace's manifest",
    )
}

val workspaceManifest: RegularFile = findWorkspaceManifest()

/**
 * `[workspace.package] version`, so that the crates, the host and the Gradle plugin have one
 * version.
 */
fun workspaceVersion(): String {
    val manifest = workspaceManifest
    var inSection = false
    for (raw in providers.fileContents(manifest).asText.get().lines()) {
        val line = raw.trim()
        if (line.startsWith("[")) {
            inSection = line == "[workspace.package]"
        } else if (inSection) {
            val match = Regex("""^version\s*=\s*"([^"]+)"$""").find(line)
            if (match != null) return match.groupValues[1]
        }
    }
    throw GradleException(
        manifest.asFile.path + ": [workspace.package] version: missing, and the published" +
            " version is read from it",
    )
}

group = "dev.framebind"
version = workspaceVersion()

pluginManager.withPlugin("maven-publish") {
    configure<PublishingExtension> {
        publications.withType<MavenPublication>().configureEach {
            pom {
                url.set(repositoryUrl)
                licenses {
                    license {
                        name.set("MIT License")
                        url.set("https://opensource.org/license/mit")
                    }
                    license {
                        name.set("Apache License, Version 2.0")
                        url.set("https://www.apache.org/licenses/LICENSE-2.0.txt")
                    }
                }
                developers {
                    // As in LICENSE-MIT.
                    developer {
                        id.set("framebind-authors")
                        name.set("The Framebind authors")
                    }
                }
                scm {
                    url.set(repositoryUrl)
                    connection.set(repositoryUrl.map { "scm:git:$it.git" })
                    developerConnection.set(
                        repositoryUrl.map {
                            "scm:git:ssh://git@" + it.removePrefix("https://") + ".git"
                        },
                    )
                }
            }
        }
    }
}

/** Adds a local repository. It is emptied before each publish, so no old file stays behind. */
fun fileRepository(name: String, location: Provider<Directory>) {
    configure<PublishingExtension> {
        repositories.maven {
            this.name = name
            url = uri(location)
        }
    }
    val capitalized = name.replaceFirstChar { it.uppercase() }
    val clean = tasks.register<Delete>("clean${capitalized}Repository") { delete(location) }
    // Several publications in one build share the clean, which runs before the first of them.
    tasks.named { it.startsWith("publish") && it.endsWith("PublicationTo${capitalized}Repository") }
        .configureEach { dependsOn(clean) }
}

pluginManager.withPlugin("maven-publish") {
    // The files for an upload to Maven Central. The folder is fixed, also for build-logic, which
    // moves its build folder.
    val staging = layout.projectDirectory.dir("build/staging-repo")
    fileRepository("staging", provider { staging })
    // For the unit tests, so that they leave the staging files alone. A project that moves its
    // build folder has to do so before it applies this file.
    fileRepository("unitTest", layout.buildDirectory.dir("unit-test-repo"))
}

pluginManager.withPlugin("java-gradle-plugin") {
    configure<GradlePluginDevelopmentExtension> {
        website.set(repositoryUrl)
        vcsUrl.set(repositoryUrl)
    }
}

/**
 * Secrets that no `gradle.properties` in the repository may set. A name that ends in a dot is a
 * prefix.
 */
val refusedPropertyNames = listOf(
    "signingKey",
    "signingKeyId",
    "signingPassword",
    "signing.",
    "gradle.publish.",
)

/**
 * Fails the build before anything is signed or published when a `gradle.properties` in the
 * repository sets a secret. The message never shows the value.
 */
abstract class CheckSecretProperties : DefaultTask() {
    /** Files that do not exist are skipped. */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.ABSOLUTE)
    abstract val files: ConfigurableFileCollection

    @get:Input
    abstract val refused: ListProperty<String>

    @TaskAction
    fun check() {
        for (file in files.files.filter { it.isFile }) {
            val properties = java.util.Properties()
            file.reader().use { properties.load(it) }
            val hit = properties.stringPropertyNames().sorted().firstOrNull { key ->
                refused.get().any { name ->
                    if (name.endsWith(".")) key.startsWith(name) else key == name
                }
            }
            if (hit != null) {
                throw GradleException(
                    "${file.path}: $hit: a signing or publishing secret is set in a file of the" +
                        " repository; set it in ~/.gradle/gradle.properties or the environment" +
                        " instead",
                )
            }
        }
    }
}

pluginManager.withPlugin("maven-publish") {
    // The `gradle.properties` of `android/` and of the module itself.
    val frameworkProperties = workspaceManifest.asFile.resolveSibling("android/gradle.properties")
    val check = tasks.register<CheckSecretProperties>("checkSecretProperties") {
        files.from(frameworkProperties, layout.projectDirectory.file("gradle.properties"))
        refused.set(refusedPropertyNames)
    }
    tasks.withType<Sign>().configureEach { dependsOn(check) }
    tasks.withType<AbstractPublishToMaven>().configureEach { dependsOn(check) }
    // The upload to the Plugin Portal.
    tasks.named { it == "publishPlugins" }.configureEach { dependsOn(check) }
}

val release = providers.gradleProperty("framebind.sign").map { it == "true" }.orElse(false)

pluginManager.withPlugin("maven-publish") {
    // Applied only here: com.gradle.plugin-publish signs in every build of a project that has the
    // signing plugin.
    if (release.get()) pluginManager.apply("signing")
}

pluginManager.withPlugin("signing") {
    // Only with `-Pframebind.sign=true`, so that no other build asks for a passphrase. The key is
    // `signingKey` with `signingPassword` and optionally `signingKeyId`, or the gpg agent's
    // `signing.gnupg.keyName`, from ~/.gradle/gradle.properties or ORG_GRADLE_PROJECT_* variables.
    if (release.get()) {
        val key = providers.gradleProperty("signingKey")
        val gnupgKeyName = providers.gradleProperty("signing.gnupg.keyName")
        if (!key.isPresent && !gnupgKeyName.isPresent) {
            throw GradleException(
                "framebind.sign: true, but neither signingKey nor signing.gnupg.keyName is set;" +
                    " set the key in ~/.gradle/gradle.properties or the environment",
            )
        }
        configure<SigningExtension> {
            if (key.isPresent) {
                useInMemoryPgpKeys(
                    providers.gradleProperty("signingKeyId").orNull,
                    key.get(),
                    providers.gradleProperty("signingPassword").orNull,
                )
            } else {
                useGpgCmd()
            }
            sign(the<PublishingExtension>().publications)
        }
    }
}
