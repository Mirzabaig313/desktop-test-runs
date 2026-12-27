// The release metadata every published Gradle artifact of the framework shares: `:host`,
// `:plugin-https`, `:plugin-connectivity`, `:plugin-file-picker`, `:plugin-secure-store` and
// `:plugin-notifications` (Maven Central) and the Gradle plugin in `build-logic` (Maven Central and
// the Gradle Plugin Portal) apply this file after their publishing plugins. It sets the group and
// version, the POM fields Maven Central asks for, the plugin's website and VCS URL, the file
// repositories `staging` and `unitTest`, and signing from the maintainer's own keys. It publishes
// nothing by itself, and refuses to sign or publish while a `gradle.properties` of the repository
// sets a signing or Plugin Portal secret.

import org.gradle.plugin.devel.GradlePluginDevelopmentExtension
import org.gradle.plugins.signing.Sign
import org.gradle.plugins.signing.SigningExtension

/**
 * The repository's address: the POM's `url` and `scm`, and the plugin's `website` and `vcsUrl`.
 * The Gradle property `framebind.repositoryUrl` replaces it, for a fork; a blank value is ignored.
 */
val repositoryUrl: Provider<String> = providers.gradleProperty("framebind.repositoryUrl")
    .filter { it.isNotBlank() }
    .orElse("https://github.com/Framebind/Framebind")

/**
 * The Cargo workspace's manifest, the root `Cargo.toml`: the nearest `Cargo.toml` in a folder
 * above the applying project's own. The projects that apply this file sit at different depths
 * below the workspace's root (`android/host`, `android/build-logic`, `plugins/<name>/android`), and no
 * folder between them and the root holds a `Cargo.toml`. Each candidate is read through
 * `providers.fileContents`, so the configuration cache tracks the files the lookup looked at.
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
 * The version of the Rust workspace (`[workspace.package] version` in the root `Cargo.toml`),
 * so the crates, the host and the plugin carry one version (D-API-12).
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
                    // The copyright holder that LICENSE-MIT names.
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

/**
 * Registers a file repository that every publication of the project can be published to. It is
 * emptied before a publish, so a file a publication no longer has does not stay behind. Gradle
 * writes each file's checksums there.
 */
fun fileRepository(name: String, location: Provider<Directory>) {
    configure<PublishingExtension> {
        repositories.maven {
            this.name = name
            url = uri(location)
        }
    }
    val capitalized = name.replaceFirstChar { it.uppercase() }
    val clean = tasks.register<Delete>("clean${capitalized}Repository") { delete(location) }
    // One task per publication, `publish<Name>PublicationTo<Repository>Repository`. Several in
    // one build share the one clean, which runs before the first of them.
    tasks.named { it.startsWith("publish") && it.endsWith("PublicationTo${capitalized}Repository") }
        .configureEach { dependsOn(clean) }
}

pluginManager.withPlugin("maven-publish") {
    // The release route's repository: what an upload to Maven Central takes, signed with
    // -Pframebind.sign=true (the release plan, section 9). Its folder is fixed, also where a
    // Gradle root moves the build folder (build-logic's own does), so the upload finds it.
    val staging = layout.projectDirectory.dir("build/staging-repo")
    fileRepository("staging", provider { staging })
    // The unit tests' own repository: a test build never passes -Pframebind.sign, so it is
    // unsigned, and a test run leaves the staging files alone. A project that moves its build
    // folder does so before it applies this file.
    fileRepository("unitTest", layout.buildDirectory.dir("unit-test-repo"))
}

pluginManager.withPlugin("java-gradle-plugin") {
    configure<GradlePluginDevelopmentExtension> {
        website.set(repositoryUrl)
        vcsUrl.set(repositoryUrl)
    }
}

/**
 * The secret properties no `gradle.properties` of the repository may set: the signing plugin's
 * (`signingKey`, `signingKeyId`, `signingPassword`, `signing.*`) and the Plugin Portal's API key
 * (`gradle.publish.*`). A name ending in a dot is a prefix.
 */
val refusedPropertyNames = listOf(
    "signingKey",
    "signingKeyId",
    "signingPassword",
    "signing.",
    "gradle.publish.",
)

/**
 * Refuses to sign or publish while a `gradle.properties` of the repository sets a secret
 * property. Gradle has read such a file by then, but nothing is signed or uploaded with what it
 * holds. Each file is loaded as `java.util.Properties` reads it (any separator, comments,
 * continuation lines). The message names the file and the property, never its value.
 */
abstract class CheckSecretProperties : DefaultTask() {
    /** The repository's `gradle.properties` files; one that does not exist is skipped. */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.ABSOLUTE)
    abstract val files: ConfigurableFileCollection

    /** The refused property names, or prefixes ending in a dot. */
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
    // The framework's gradle.properties (`android/`, found from the Cargo workspace,
    // whatever the module's depth) and the module's own, from every Gradle root that includes
    // the module.
    val frameworkProperties = workspaceManifest.asFile.resolveSibling("android/gradle.properties")
    val check = tasks.register<CheckSecretProperties>("checkSecretProperties") {
        files.from(frameworkProperties, layout.projectDirectory.file("gradle.properties"))
        refused.set(refusedPropertyNames)
    }
    tasks.withType<Sign>().configureEach { dependsOn(check) }
    tasks.withType<AbstractPublishToMaven>().configureEach { dependsOn(check) }
    // The Plugin Portal upload of com.gradle.plugin-publish.
    tasks.named { it == "publishPlugins" }.configureEach { dependsOn(check) }
}

val release = providers.gradleProperty("framebind.sign").map { it == "true" }.orElse(false)

pluginManager.withPlugin("maven-publish") {
    // Build-logic names no `signing` in its plugins block: com.gradle.plugin-publish signs every
    // publication of a project that has the signing plugin, with or without the switch below.
    if (release.get()) pluginManager.apply("signing")
}

pluginManager.withPlugin("signing") {
    // Signing runs only on the release route: with `-Pframebind.sign=true`, which the
    // maintainer passes to the publish that makes the upload's files (the release plan,
    // section 9). Ordinary builds, the unit tests' publish and `publishToMavenLocal`
    // never sign, even with a key in ~/.gradle/gradle.properties, so no gpg agent asks for a
    // passphrase during a build or a test.
    // The key: in memory (`signingKey`, `signingPassword`, optionally `signingKeyId`), or the
    // gpg agent (`signing.gnupg.keyName`, `signing.gnupg.passphrase`), both from the
    // maintainer's ~/.gradle/gradle.properties or ORG_GRADLE_PROJECT_* variables.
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
