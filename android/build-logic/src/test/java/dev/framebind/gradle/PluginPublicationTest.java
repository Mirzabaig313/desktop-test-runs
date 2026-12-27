package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.io.Reader;
import java.nio.file.Files;
import java.util.List;
import java.util.Properties;
import java.util.TreeSet;
import org.junit.Test;

/**
 * What this build publishes to Maven Central and the Plugin Portal: the plugin's POM, its marker's
 * POM, the files both write to a Maven repository, and the portal's metadata (display name,
 * description, tags, website, VCS URL), read from the files the build writes before the tests run.
 */
public class PluginPublicationTest {
    private static final String REPOSITORY = "https://github.com/Framebind/Framebind";

    private static File generated(String property) {
        String path = System.getProperty(property);
        assertTrue("the test task passes " + property, path != null);
        File file = new File(path);
        assertTrue(path, file.isFile());
        return file;
    }

    private static String read(String property) throws IOException {
        return Files.readString(generated(property).toPath());
    }

    private static String version() {
        return System.getProperty("framebind.test.version");
    }

    /** The {@code version} of {@code [workspace.package]}, read from its fixed path. */
    private static String workspaceVersion() throws IOException {
        String manifest = Files.readString(new File("../../Cargo.toml").toPath());
        String section = manifest.substring(manifest.indexOf("[workspace.package]"));
        String line = section.lines().filter(text -> text.startsWith("version")).findFirst()
                .orElseThrow();
        return line.substring(line.indexOf('"') + 1, line.lastIndexOf('"'));
    }

    /** The fields Maven Central asks for in every POM, a marker's included. */
    private static void assertCentralFields(String pom) {
        for (String field : List.of(
                "<name>Framebind app plugin</name>",
                "<description>Builds a Framebind app",
                "<url>" + REPOSITORY + "</url>",
                "<name>MIT License</name>",
                "<name>Apache License, Version 2.0</name>",
                "<developer>",
                "<name>The Framebind authors</name>",
                "<connection>scm:git:" + REPOSITORY + ".git</connection>",
                "<developerConnection>scm:git:ssh://git@github.com/Framebind/Framebind.git"
                        + "</developerConnection>")) {
            assertTrue(field + " in " + pom, pom.contains(field));
        }
    }

    /**
     * Asserts that a module's folder in the unit tests' repository holds {@code files}, each with
     * Gradle's four checksums, and no other: no signature, as no test build passes the switch.
     */
    private static void assertPublished(String module, List<String> files) {
        String path = System.getProperty("framebind.test.unitTestRepository");
        assertTrue("the test task passes framebind.test.unitTestRepository", path != null);
        TreeSet<String> expected = new TreeSet<>();
        for (String file : files) {
            for (String suffix : List.of("", ".md5", ".sha1", ".sha256", ".sha512")) {
                expected.add(file + suffix);
            }
        }
        String[] found = new File(path, module + "/" + version()).list();
        assertTrue(module + " is published", found != null);
        assertEquals(expected, new TreeSet<>(List.of(found)));
    }

    private static Properties metadata() throws IOException {
        Properties properties = new Properties();
        try (Reader reader = Files.newBufferedReader(
                generated("framebind.test.pluginMetadata").toPath())) {
            properties.load(reader);
        }
        return properties;
    }

    @Test
    public void thePluginPomHasTheWorkspaceVersion() throws IOException {
        String pom = read("framebind.test.pluginPom");
        assertTrue(pom, pom.contains("<groupId>dev.framebind</groupId>"));
        assertTrue(pom, pom.contains("<artifactId>framebind-gradle-plugin</artifactId>"));
        assertTrue(pom, pom.contains(
                "<version>" + System.getProperty("framebind.test.version") + "</version>"));
        assertTrue(pom, pom.contains("<name>MIT License</name>"));
        assertTrue(pom, pom.contains("<name>Apache License, Version 2.0</name>"));
        assertTrue(pom, pom.contains("<url>" + REPOSITORY + "</url>"));
    }

    @Test
    public void theMarkerPomPointsAtThePluginJar() throws IOException {
        String pom = read("framebind.test.markerPom");
        assertTrue(pom, pom.contains("<groupId>dev.framebind.app</groupId>"));
        assertTrue(pom, pom.contains(
                "<artifactId>dev.framebind.app.gradle.plugin</artifactId>"));
        assertTrue(pom, pom.contains("<name>Framebind app plugin</name>"));
        String dependency = pom.substring(pom.indexOf("<dependency>"));
        assertTrue(pom, dependency.contains("<groupId>dev.framebind</groupId>"));
        assertTrue(pom, dependency.contains("<artifactId>framebind-gradle-plugin</artifactId>"));
        assertTrue(pom, dependency.contains(
                "<version>" + System.getProperty("framebind.test.version") + "</version>"));
    }

    @Test
    public void theVersionIsTheWorkspaces() throws IOException {
        assertEquals(workspaceVersion(), version());
    }

    @Test
    public void bothPomsHaveCentralsFields() throws IOException {
        assertCentralFields(read("framebind.test.pluginPom"));
        assertCentralFields(read("framebind.test.markerPom"));
    }

    /** Central asks for no JAR beside a POM with this packaging. */
    @Test
    public void theMarkerIsAPomWithOneDependency() throws IOException {
        String pom = read("framebind.test.markerPom");
        assertTrue(pom, pom.contains("<packaging>pom</packaging>"));
        assertEquals(pom, 2, pom.split("<dependency>", -1).length);
    }

    @Test
    public void thePluginIsPublishedWithSourcesAndJavadoc() {
        String base = "framebind-gradle-plugin-" + version();
        assertPublished("dev/framebind/framebind-gradle-plugin", List.of(
                base + ".jar",
                base + "-sources.jar",
                base + "-javadoc.jar",
                base + ".module",
                base + ".pom"));
    }

    @Test
    public void theMarkerIsPublishedAsAPomAlone() {
        assertPublished("dev/framebind/app/dev.framebind.app.gradle.plugin",
                List.of("dev.framebind.app.gradle.plugin-" + version() + ".pom"));
    }

    @Test
    public void thePortalMetadataIsSet() throws IOException {
        Properties metadata = metadata();
        assertEquals("dev.framebind.app", metadata.getProperty("id"));
        assertEquals("Framebind app plugin", metadata.getProperty("displayName"));
        assertTrue(metadata.getProperty("description").startsWith("Builds a Framebind app's"));
        assertEquals("android,rust,ui,framebind", metadata.getProperty("tags"));
        assertEquals(REPOSITORY, metadata.getProperty("website"));
        assertEquals(REPOSITORY, metadata.getProperty("vcsUrl"));
    }
}
