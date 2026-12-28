package dev.framebind.host.plugin

import java.io.File

/**
 * For tests: checks what a module publishes to Maven Central. Each published module has a
 * `ReleasePublicationTest`. The module applies `android/gradle/release-publication.gradle.kts`,
 * which publishes to a local folder before the tests run. A failed check throws [AssertionError]
 * with the text it looked in.
 *
 * The version comes from the Rust workspace's `Cargo.toml` at a fixed path and not from the build,
 * so that a build that reads the wrong version fails.
 *
 * @param artifactId the artifact id in the group `dev.framebind`.
 * @param pomName the POM's `<name>`.
 * @param descriptionStart the first words of the POM's `<description>`.
 * @param workspaceManifest the path of the root `Cargo.toml` from the module's folder.
 * @param publishesTestFixtures true for `:host` only, whose fixtures plugin authors use.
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

    /** The POM's group, artifact id, version and packaging. */
    fun checkCoordinates() {
        expectIn(pom, "<groupId>dev.framebind</groupId>")
        expectIn(pom, "<artifactId>$artifactId</artifactId>")
        expectIn(pom, "<version>$workspaceVersion</version>")
        expectIn(pom, "<packaging>aar</packaging>")
    }

    /** The POM fields that Maven Central asks for. */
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
     * A plugin depends on `dev.framebind:host` and the Kotlin standard library, and on nothing
     * else.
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

    /** A plugin's Gradle module file names `host`, and neither test fixtures nor JUnit. */
    fun checkModuleFileNamesNoTestFixtures() {
        val module = publishedFolder().resolve("$artifactId-$workspaceVersion.module").readText()
        expectIn(module, "\"module\": \"host\"")
        expect(!module.contains("test-fixtures")) { module }
        expect(!module.contains("junit")) { module }
    }

    /**
     * The published folder holds the files that Maven Central needs with their checksums, and no
     * other. There is no signature, since test builds do not sign.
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
