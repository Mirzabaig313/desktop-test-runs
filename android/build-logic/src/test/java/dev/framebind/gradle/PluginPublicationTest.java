package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.io.Reader;
import java.nio.file.Files;
import java.util.Properties;
import org.junit.Test;

/**
 * What this build publishes for the Plugin Portal: the plugin's POM, its marker's POM and the
 * portal's metadata (display name, description, tags, website, VCS URL), read from the files the
 * build generates before the tests run.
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
