package dev.framebind.host.plugin

import java.io.File

/**
 * Tests only (`:host`'s test fixtures; never in the app): the checks of what a module publishes
 * to Maven Central, shared by every published module's `ReleasePublicationTest` (`:host` and the
 * plugins). The module applies `android/gradle/release-publication.gradle.kts`, which publishes
 * the release variant to the unit tests' file repository before they run and passes the release
 * POM and that repository in the system properties `framebind.test.releasePom` and
 * `framebind.test.unitTestRepository`. Each check throws [AssertionError] on a mismatch, with the
 * text it looked in.
 *
 * The version is read from the Rust workspace's `Cargo.toml`, not passed in by the build, so a
 * wrong version source fails; [workspaceManifest] is its fixed path from the module's folder
 * (the tests' working folder), not the build script's walk up to the nearest `Cargo.toml`, so a
 * stray manifest in between fails too.
 *
 * @param artifactId the publication's artifact id in group `dev.framebind`.
 * @param pomName the POM's whole `<name>`.
 * @param descriptionStart the first words of the POM's `<description>`.
 * @param workspaceManifest the path of `framebind/Cargo.toml` from the module's folder.
 * @param publishesTestFixtures whether the module publishes its own test fixtures (`:host` does,
 * for plugin authors; a plugin publishes none).
 */
class ReleasePublication(
    private val artifactId: String,
    private val pomName: String,
    private val descriptionStart: String,
    private val workspaceManifest: String,
    private val publishesTestFixtures: Boolean = false,
) {
    private fun generated(property: String): File {
        val path = System.getProperty(property)
            ?: error("the test task passes $property")
        return File(path)
    }

    private val pom: String by lazy { generated("framebind.test.releasePom").readText() }

    /** The `version` of `[workspace.package]` in [workspaceManifest]. */
    val workspaceVersion: String by lazy {
        val module = File(System.getProperty("user.dir") ?: ".").absoluteFile
        val manifest = module.resolve(workspaceManifest).normalize()
        check(manifest.isFile) { "$manifest not found" }
        val section = manifest.readText()
            .substringAfter("[workspace.package]")
            .substringBefore("\n[")
        Regex("""(?m)^version\s*=\s*"([^"]+)"""").find(section)?.groupValues?.get(1)
            ?: error("$manifest: [workspace.package] version: missing")
    }

    /** The POM's group, artifact id, version (the workspace's) and `aar` packaging. */
    fun checkCoordinates() {
        expectIn(pom, "<groupId>dev.framebind</groupId>")
        expectIn(pom, "<artifactId>$artifactId</artifactId>")
        expectIn(pom, "<version>$workspaceVersion</version>")
        expectIn(pom, "<packaging>aar</packaging>")
    }

    /** The POM fields Maven Central asks for: name, description, URL, licences, developer, SCM. */
    fun checkCentralFields() {
        expectIn(pom, "<name>$pomName</name>")
        expectIn(pom, "<description>$descriptionStart")
        expectIn(pom, "<url>https://github.com/Framebind/Framebind</url>")
        expectIn(pom, "<name>MIT License</name>")
        expectIn(pom, "<name>Apache License, Version 2.0</name>")
        expectIn(pom, "<developer>")
        expectIn(pom, "<connection>scm:git:https://github.com/Framebind/Framebind.git")
    }

    /**
     * A plugin's POM: `dev.framebind:host` at the workspace's version in scope `compile`, the
     * Kotlin standard library the Kotlin plugin adds (as it does to `:host`'s POM), and nothing
     * else (no test dependency, no test fixtures).
     */
    fun checkDependsOnHostOnly() {
        val dependencies = Regex("""(?s)<dependency>(.*?)</dependency>""")
            .findAll(pom).map { it.groupValues[1].replace(Regex("""\s+"""), "") }.toList()
        val host = "<groupId>dev.framebind</groupId><artifactId>host</artifactId>" +
            "<version>$workspaceVersion</version><scope>compile</scope>"
        expect(dependencies.contains(host)) { dependencies.toString() }
        val stdlib = "<groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId>"
        val others = dependencies.filterNot { it == host || it.startsWith(stdlib) }
        expect(others.isEmpty()) { "expected no other dependency, found $others" }
    }

    /** A plugin's Gradle module file: it names `host`, and no test fixtures and no JUnit. */
    fun checkModuleFileNamesNoTestFixtures() {
        val module = publishedFolder().resolve("$artifactId-$workspaceVersion.module").readText()
        expectIn(module, "\"module\": \"host\"")
        expect(!module.contains("test-fixtures")) { module }
        expect(!module.contains("junit")) { module }
    }

    /**
     * The published folder holds every file Central needs, each with its `.md5` and `.sha1`: the
     * `aar`, the sources and javadoc JARs, the POM, the module file, and the test fixtures' `aar`
     * when [publishesTestFixtures]; no signature (signing runs only with -Pframebind.sign=true,
     * which no test build passes) and no other file.
     */
    fun checkPublishedFolder() {
        val folder = publishedFolder()
        val names = folder.list()?.toSortedSet() ?: error("$folder holds no publication")
        val base = "$artifactId-$workspaceVersion"
        val artifacts = listOfNotNull(
            "$base.aar",
            "$base-sources.jar",
            "$base-javadoc.jar",
            if (publishesTestFixtures) "$base-test-fixtures.aar" else null,
            "$base.pom",
            "$base.module",
        )
        for (artifact in artifacts) {
            for (suffix in listOf("", ".md5", ".sha1")) {
                expect(names.contains(artifact + suffix)) { names.toString() }
            }
        }
        if (!publishesTestFixtures) {
            // The module's tests use :host's test fixtures; none of the module's own is published.
            expect(names.none { it.contains("test-fixtures") }) { names.toString() }
        }
        expect(names.none { it.endsWith(".asc") }) { names.toString() }
        val unexpected = names.filterNot { name -> artifacts.any { name.startsWith(it) } }
        expect(unexpected.isEmpty()) { "expected no other file, found $unexpected" }
    }

    private fun publishedFolder(): File =
        generated("framebind.test.unitTestRepository")
            .resolve("dev/framebind/$artifactId/$workspaceVersion")

    private fun expectIn(text: String, part: String) = expect(text.contains(part)) { text }

    private fun expect(condition: Boolean, message: () -> String) {
        if (!condition) throw AssertionError(message())
    }
}
