package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.GradleRunner;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The shared release script ({@code android/gradle/publishing.gradle.kts}) that {@code :host},
 * {@code :plugin-https} and the Gradle plugin apply: the version from the Cargo workspace, the
 * group, the POM fields Maven Central asks for, the repository URL property, the plugin's website
 * and VCS URL, and signing only from keys outside the repository. Each case builds a small Java
 * library in a folder laid out as {@code framebind/android/<module>}, offline, publishing into its
 * own local repository; the cases of a module three folders deep add
 * {@code framebind/plugins/deep/android}, laid out as a plugin's Kotlin half is.
 */
public class PublishingScriptTest {
    /** The fixture tree; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String VERSION = "9.8.7";
    private static final String DEFAULT_URL = "https://github.com/Framebind/Framebind";
    private static final String SECRET_MARKER = "do-not-print-this-key";

    private File framebind;
    private File android;
    private File repository;

    @Before
    public void writeFixture() throws IOException {
        File root = folder.getRoot().getCanonicalFile();
        framebind = new File(root, "framebind");
        android = new File(framebind, "android");
        repository = new File(root, "m2");
        writeCargo("[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"" + VERSION
                + "\"\nedition = \"2024\"\n");
        write(android, "settings.gradle.kts",
                "rootProject.name = \"fixture\"\ninclude(\":lib\")\ninclude(\":plugin\")\n");
        write(android, "lib/build.gradle.kts", String.join("\n",
                "plugins { `java-library`; `maven-publish`; signing }",
                "apply(from = \"" + script() + "\")",
                "publishing { publications { create<MavenPublication>(\"release\") {",
                "    from(components[\"java\"])",
                "    artifactId = \"lib\"",
                "    pom { name.set(\"Fixture\"); description.set(\"A fixture library.\") }",
                "} } }",
                ""));
        write(android, "plugin/build.gradle.kts", String.join("\n",
                "plugins { `java-gradle-plugin` }",
                "apply(from = \"" + script() + "\")",
                "gradlePlugin { plugins { create(\"fixture\") {",
                "    id = \"dev.framebind.fixture\"",
                "    implementationClass = \"dev.framebind.Fixture\"",
                "} } }",
                "tasks.register(\"printUrls\") {",
                "    val website = gradlePlugin.website",
                "    val vcsUrl = gradlePlugin.vcsUrl",
                "    doLast { println(\"website=\" + website.orNull + \" vcsUrl=\" + vcsUrl.orNull) }",
                "}",
                ""));
    }

    /**
     * Adds the module {@code :deep} in {@code framebind/plugins/deep/android}, three folders below
     * {@code framebind/}, as the settings of a root include a plugin's Kotlin half.
     */
    private void writeDeepModule() throws IOException {
        write(android, "settings.gradle.kts", String.join("\n",
                "rootProject.name = \"fixture\"",
                "include(\":lib\")",
                "include(\":plugin\")",
                "include(\":deep\")",
                "project(\":deep\").projectDir = file(\"../plugins/deep/android\")",
                ""));
        write(framebind, "plugins/deep/android/build.gradle.kts", String.join("\n",
                "plugins { `java-library`; `maven-publish`; signing }",
                "apply(from = \"" + script() + "\")",
                "publishing { publications { create<MavenPublication>(\"release\") {",
                "    from(components[\"java\"])",
                "    artifactId = \"deep\"",
                "    pom { name.set(\"Deep\"); description.set(\"A fixture three deep.\") }",
                "} } }",
                ""));
    }

    private static String script() {
        String path = System.getProperty("framebind.test.publishingScript");
        assertTrue("the test task passes the publishing script's path",
                path != null && new File(path).isFile());
        return path.replace("\\", "/");
    }

    private void writeCargo(String text) throws IOException {
        write(framebind, "Cargo.toml", text);
    }

    private static void write(File base, String path, String text) throws IOException {
        File file = new File(base, path);
        Files.createDirectories(file.getParentFile().toPath());
        Files.writeString(file.toPath(), text);
    }

    private GradleRunner runner(String... arguments) {
        List<String> all = new ArrayList<>(List.of(
                "--offline",
                "--stacktrace",
                "--configuration-cache",
                "-Dmaven.repo.local=" + repository.getPath()));
        all.addAll(List.of(arguments));
        return GradleFixture.testKit().withProjectDir(android).withArguments(all);
    }

    private File published(String name) {
        return new File(repository, "dev/framebind/lib/" + VERSION + "/" + name);
    }

    private String pom() throws IOException {
        return Files.readString(published("lib-" + VERSION + ".pom").toPath());
    }

    @Test
    public void thePomCarriesCentralsFields() throws IOException {
        BuildResult result = runner(":lib:publishToMavenLocal").build();
        assertTrue(result.getOutput(),
                result.getOutput().contains("Configuration cache entry stored."));
        String pom = pom();
        assertTrue(pom, pom.contains("<groupId>dev.framebind</groupId>"));
        assertTrue(pom, pom.contains("<artifactId>lib</artifactId>"));
        assertTrue(pom, pom.contains("<version>" + VERSION + "</version>"));
        assertTrue(pom, pom.contains("<name>Fixture</name>"));
        assertTrue(pom, pom.contains("<description>A fixture library.</description>"));
        assertTrue(pom, pom.contains("<url>" + DEFAULT_URL + "</url>"));
        assertTrue(pom, pom.contains("<name>MIT License</name>"));
        assertTrue(pom, pom.contains("<name>Apache License, Version 2.0</name>"));
        assertTrue(pom, pom.contains("<developers>"));
        assertTrue(pom, pom.contains(
                "<connection>scm:git:" + DEFAULT_URL + ".git</connection>"));
        assertTrue(pom, pom.contains("<developerConnection>"
                + "scm:git:ssh://git@github.com/Framebind/Framebind.git</developerConnection>"));
    }

    @Test
    public void theUrlPropertyReplacesTheDefault() throws IOException {
        String url = "https://example.invalid/framebind";
        runner(":lib:publishToMavenLocal", "-Pframebind.repositoryUrl=" + url).build();
        String pom = pom();
        assertTrue(pom, pom.contains("<url>" + url + "</url>"));
        assertTrue(pom, pom.contains("<connection>scm:git:" + url + ".git</connection>"));
        assertFalse(pom, pom.contains(DEFAULT_URL));
    }

    @Test
    public void aBlankUrlPropertyKeepsTheDefault() throws IOException {
        runner(":lib:publishToMavenLocal", "-Pframebind.repositoryUrl=").build();
        assertTrue(pom(), pom().contains("<url>" + DEFAULT_URL + "</url>"));
    }

    @Test
    public void withoutKeysNothingIsSigned() throws IOException {
        runner(":lib:publishToMavenLocal").build();
        assertTrue(published("lib-" + VERSION + ".jar").isFile());
        assertFalse(published("lib-" + VERSION + ".jar.asc").exists());
        assertFalse(published("lib-" + VERSION + ".pom.asc").exists());
    }

    @Test
    public void aKeyWithoutTheReleaseSwitchSignsNothing() throws IOException {
        // Fake, non-secret values: signing with either would fail or start gpg.
        runner(":lib:publishToMavenLocal",
                "-PsigningKey=not-a-key",
                "-PsigningPassword=not-a-password",
                "-Psigning.gnupg.keyName=not-a-key-name").build();
        assertTrue(published("lib-" + VERSION + ".jar").isFile());
        assertFalse(published("lib-" + VERSION + ".jar.asc").exists());
        assertFalse(published("lib-" + VERSION + ".pom.asc").exists());
    }

    @Test
    public void theReleaseSwitchWithoutAKeyFails() {
        BuildResult result =
                runner(":lib:publishToMavenLocal", "-Pframebind.sign=true").buildAndFail();
        assertTrue(result.getOutput(), result.getOutput().contains(
                "framebind.sign: true, but neither signingKey nor signing.gnupg.keyName is set;"
                        + " set the key in ~/.gradle/gradle.properties or the environment"));
    }

    /** Publishes with {@code line} in the root {@code gradle.properties}: refused, no value. */
    private void assertRefused(String line, String key) throws IOException {
        write(android, "gradle.properties", line + "\n");
        BuildResult result = runner(":lib:publishToMavenLocal").buildAndFail();
        String output = result.getOutput();
        assertTrue(output, output.contains(new File(android, "gradle.properties").getPath()
                + ": " + key + ": a signing or publishing secret is set in a file of the"
                + " repository; set it in ~/.gradle/gradle.properties or the environment"
                + " instead"));
        assertFalse(output, output.contains(SECRET_MARKER));
        assertFalse(published("lib-" + VERSION + ".jar").exists());
    }

    @Test
    public void aRepositoryKeyRefusesThePublish() throws IOException {
        assertRefused("signingKey=" + SECRET_MARKER, "signingKey");
    }

    @Test
    public void aKeyAfterWhitespaceIsRefused() throws IOException {
        assertRefused("signingKey " + SECRET_MARKER, "signingKey");
    }

    @Test
    public void aGnupgPassphraseAfterAColonIsRefused() throws IOException {
        assertRefused("signing.gnupg.passphrase:" + SECRET_MARKER, "signing.gnupg.passphrase");
    }

    @Test
    public void aPluginPortalSecretIsRefused() throws IOException {
        assertRefused("gradle.publish.secret = " + SECRET_MARKER, "gradle.publish.secret");
    }

    @Test
    public void aModulesOwnPropertiesFileIsChecked() throws IOException {
        write(android, "lib/gradle.properties", "signingPassword=" + SECRET_MARKER + "\n");
        BuildResult result = runner(":lib:publishToMavenLocal").buildAndFail();
        assertTrue(result.getOutput(), result.getOutput().contains(
                new File(android, "lib/gradle.properties").getPath() + ": signingPassword: "));
        assertFalse(result.getOutput(), result.getOutput().contains(SECRET_MARKER));
    }

    @Test
    public void aCommentedKeyIsNotRefused() throws IOException {
        write(android, "gradle.properties", "! signingKey=" + SECRET_MARKER + "\n");
        runner(":lib:publishToMavenLocal").build();
        assertTrue(published("lib-" + VERSION + ".jar").isFile());
    }

    @Test
    public void aMissingWorkspaceVersionFailsNamingTheFile() throws IOException {
        writeCargo("[workspace]\nmembers = []\n\n[workspace.package]\nedition = \"2024\"\n");
        BuildResult result = runner(":lib:publishToMavenLocal").buildAndFail();
        assertTrue(result.getOutput(), result.getOutput().contains(
                new File(framebind, "Cargo.toml").getPath()
                        + ": [workspace.package] version: missing, and the published version is"
                        + " read from it"));
    }

    @Test
    public void aModuleThreeFoldersDeepGetsTheVersion() throws IOException {
        writeDeepModule();
        runner(":deep:publishToMavenLocal").build();
        File deepPom = new File(repository,
                "dev/framebind/deep/" + VERSION + "/deep-" + VERSION + ".pom");
        String pom = Files.readString(deepPom.toPath());
        assertTrue(pom, pom.contains("<version>" + VERSION + "</version>"));
        assertTrue(pom, pom.contains("<name>MIT License</name>"));
    }

    @Test
    public void aDeepModuleChecksTheFrameworksProperties() throws IOException {
        writeDeepModule();
        write(android, "gradle.properties", "signingKey=" + SECRET_MARKER + "\n");
        BuildResult result = runner(":deep:publishToMavenLocal").buildAndFail();
        assertTrue(result.getOutput(), result.getOutput().contains(
                new File(android, "gradle.properties").getPath() + ": signingKey: "));
        assertFalse(result.getOutput(), result.getOutput().contains(SECRET_MARKER));
    }

    // Assumes no folder above the system's temporary folder holds a Cargo.toml: the script's walk
    // goes up to the file system root, so such a file would be found instead and the build pass.
    @Test
    public void noCargoManifestAboveFailsNamingTheFolder() throws IOException {
        Files.delete(new File(framebind, "Cargo.toml").toPath());
        BuildResult result = runner(":lib:publishToMavenLocal").buildAndFail();
        assertTrue(result.getOutput(), result.getOutput().contains(
                new File(android, "lib").getPath() + ": no Cargo.toml in a folder above it, and"
                        + " the published version is read from the Cargo workspace's"
                        + " manifest"));
    }

    @Test
    public void websiteAndVcsUrlAreTheRepository() {
        BuildResult result = runner(":plugin:printUrls").build();
        assertTrue(result.getOutput(), result.getOutput().contains(
                "website=" + DEFAULT_URL + " vcsUrl=" + DEFAULT_URL));
        String group = runner(":plugin:properties").build().getOutput();
        assertTrue(group, group.contains("group: dev.framebind"));
        assertTrue(group, group.contains("version: " + VERSION));
        assertEquals(-1, group.indexOf("version: unspecified"));
    }
}
