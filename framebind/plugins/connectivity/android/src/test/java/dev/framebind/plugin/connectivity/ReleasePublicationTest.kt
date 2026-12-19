package dev.framebind.plugin.connectivity

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What `:plugin-connectivity` publishes to Maven Central: the release POM, and the files the
 * publication writes to the unit tests' file repository before they run, against the
 * coordinates, the POM fields, the one dependency and the files Central asks for. The version is
 * read here from the Rust workspace's `Cargo.toml`, not passed in by the build, so a wrong
 * version source fails.
 */
class ReleasePublicationTest {
    private fun generated(property: String): File {
        val path = System.getProperty(property)
            ?: error("the test task passes $property")
        return File(path)
    }

    private val pom: String by lazy { generated("framebind.test.releasePom").readText() }

    /**
     * The version in `framebind/Cargo.toml`, read by its fixed path from the module's folder
     * (`plugins/connectivity/android`, the tests' working folder), not by the build script's walk
     * up to the nearest `Cargo.toml`, so a stray manifest in between fails this test.
     */
    private val workspaceVersion: String by lazy {
        val module = File(System.getProperty("user.dir") ?: ".").absoluteFile
        val manifest = module.resolve("../../../Cargo.toml").normalize()
        check(manifest.isFile) { "$manifest not found" }
        val section = manifest.readText()
            .substringAfter("[workspace.package]")
            .substringBefore("\n[")
        Regex("""(?m)^version\s*=\s*"([^"]+)"""").find(section)?.groupValues?.get(1)
            ?: error("$manifest: [workspace.package] version: missing")
    }

    @Test
    fun thePomHasThePluginsCoordinates() {
        assertTrue(pom, pom.contains("<groupId>dev.framebind</groupId>"))
        assertTrue(pom, pom.contains("<artifactId>plugin-connectivity</artifactId>"))
        assertTrue(pom, pom.contains("<version>$workspaceVersion</version>"))
        assertTrue(pom, pom.contains("<packaging>aar</packaging>"))
    }

    @Test
    fun thePomHasCentralsRequiredFields() {
        assertTrue(pom, pom.contains("<name>Framebind connectivity plugin</name>"))
        assertTrue(pom, pom.contains("<description>The connectivity plugin of Framebind"))
        assertTrue(pom, pom.contains("<url>https://github.com/Framebind/Framebind</url>"))
        assertTrue(pom, pom.contains("<name>MIT License</name>"))
        assertTrue(pom, pom.contains("<name>Apache License, Version 2.0</name>"))
        assertTrue(pom, pom.contains("<developer>"))
        assertTrue(
            pom,
            pom.contains("<connection>scm:git:https://github.com/Framebind/Framebind.git"),
        )
    }

    @Test
    fun thePomDependsOnTheHostAtThisVersion() {
        val dependencies = Regex("""(?s)<dependency>(.*?)</dependency>""")
            .findAll(pom).map { it.groupValues[1].replace(Regex("""\s+"""), "") }.toList()
        val host = "<groupId>dev.framebind</groupId><artifactId>host</artifactId>" +
            "<version>$workspaceVersion</version><scope>compile</scope>"
        assertTrue(dependencies.toString(), dependencies.contains(host))
        // The Kotlin plugin adds the standard library, as it does to :host's POM; nothing else
        // (no test dependency, no test fixtures) is listed.
        val stdlib = "<groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId>"
        val others = dependencies.filterNot { it == host || it.startsWith(stdlib) }
        assertEquals(emptyList<String>(), others)
    }

    @Test
    fun theModuleFileNamesNoTestFixtures() {
        val folder = publishedFolder()
        val module = folder.resolve("plugin-connectivity-$workspaceVersion.module").readText()
        assertTrue(module, module.contains("\"module\": \"host\""))
        assertFalse(module, module.contains("test-fixtures"))
        assertFalse(module, module.contains("junit"))
    }

    @Test
    fun thePublishedFolderHoldsEveryFileCentralNeeds() {
        val folder = publishedFolder()
        val names = folder.list()?.toSortedSet() ?: error("$folder holds no publication")
        val artifacts = listOf(
            "plugin-connectivity-$workspaceVersion.aar",
            "plugin-connectivity-$workspaceVersion-sources.jar",
            "plugin-connectivity-$workspaceVersion-javadoc.jar",
            "plugin-connectivity-$workspaceVersion.pom",
            "plugin-connectivity-$workspaceVersion.module",
        )
        for (artifact in artifacts) {
            for (suffix in listOf("", ".md5", ".sha1")) {
                assertTrue(names.toString(), names.contains(artifact + suffix))
            }
        }
        // The module's tests use :host's test fixtures; none of the module's own is published.
        assertTrue(names.toString(), names.none { it.contains("test-fixtures") })
        // Signing runs only with -Pframebind.sign=true, which no test build passes.
        assertTrue(names.toString(), names.none { it.endsWith(".asc") })
        val unexpected = names.filterNot { name -> artifacts.any { name.startsWith(it) } }
        assertEquals(emptyList<String>(), unexpected)
    }

    private fun publishedFolder(): File =
        generated("framebind.test.unitTestRepository")
            .resolve("dev/framebind/plugin-connectivity/$workspaceVersion")
}
