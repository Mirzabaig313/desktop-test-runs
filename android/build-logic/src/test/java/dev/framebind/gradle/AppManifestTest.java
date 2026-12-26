package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;
import static org.junit.Assume.assumeFalse;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** The manifest reader on the fixture manifests in {@code src/test/resources/manifests/}. */
public class AppManifestTest {
    /** Each case's root: the Cargo workspace ({@code ..}) and the Gradle root ({@code ..}). */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    @Test
    public void validManifestIsRead() throws IOException {
        AppManifest manifest = AppManifest.read(stage("valid", true));
        assertEquals("dev.framebind.example", manifest.getApplicationId());
        assertEquals(java.util.Set.of("android.permission.CAMERA"), manifest.getPermissions());
        assertFalse(manifest.allowsScreenshots());
    }

    @Test
    public void unknownKeyFails() throws IOException {
        File file = stage("unknown-key", true);
        assertFails(file, "framebind-app: " + file.getPath() + ": app.android.idd: unknown key");
    }

    @Test
    public void duplicateKeyFails() throws IOException {
        File file = stage("duplicate-key", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": app.rust.crate: given twice, on lines 5 and 6");
    }

    @Test
    public void continuationLineFails() throws IOException {
        File file = stage("continuation-line", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": app.rust.crate: line 5 ends in a backslash; a value continued on the"
                        + " next line is not accepted");
    }

    @Test
    public void missingFileFails() throws IOException {
        File file = new File(folder.getRoot().getCanonicalFile(), "app/framebind-app.properties");
        assertFails(
                file, "framebind-app: " + file.getPath() + ": framebindApp.manifest: no such file");
    }

    @Test
    public void missingIdFails() throws IOException {
        File file = stage("missing-id", true);
        assertFails(
                file,
                "framebind-app: " + file.getPath() + ": app.android.id: required, and missing");
    }

    @Test
    public void badIdFails() throws IOException {
        File file = stage("bad-id", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": app.android.id: not an application id (two or more names joined by"
                        + " dots, each a letter followed by letters, digits or underscores)");
    }

    @Test
    public void missingCrateFails() throws IOException {
        File file = stage("missing-crate", true);
        assertFails(
                file,
                "framebind-app: " + file.getPath() + ": app.rust.crate: required, and missing");
    }

    @Test
    public void workspaceWithoutCargoTomlFails() throws IOException {
        File file = stage("valid", false);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": app.rust.workspace: the folder holds no Cargo.toml");
    }

    @Test
    public void pluginEntryWithoutClassFails() throws IOException {
        File file = stage("plugin-entry-without-class", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": plugin.framebind-plugin-demo.class: required with"
                        + " plugin.framebind-plugin-demo.module, and missing");
    }

    @Test
    public void permissionNotTrueFails() throws IOException {
        File file = stage("permission-not-true", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": permission.android.permission.CAMERA: the value must be true");
    }

    @Test
    public void badEnvNameFails() throws IOException {
        File file = stage("bad-env-name", true);
        String message =
                assertFails(
                        file,
                        "framebind-app: "
                                + file.getPath()
                                + ": app.env.api_host: the name after app.env. must be upper-case"
                                + " letters, digits and underscores, starting with a letter");
        assertFalse(message.contains("value-of-the-bad-name"));
    }

    @Test
    public void envValueNeverAppearsInTheMessage() throws IOException {
        File file = stage("env-value-not-in-message", true);
        String message =
                assertFails(
                        file,
                        "framebind-app: "
                                + file.getPath()
                                + ": app.env.API_HOST: the value holds a control character");
        assertFalse(message.contains("do-not-print-this"));
    }

    @Test
    public void escapedDuplicateKeyFails() throws IOException {
        File file = stage("escaped-duplicate-key", true);
        assertFails(
                file,
                "framebind-app: "
                        + file.getPath()
                        + ": app.rust\\\\.crate: line 7 holds a backslash in its key; write the key"
                        + " without escapes");
    }

    @Test
    public void unreadableFileFails() throws IOException {
        File file = stage("valid", true);
        assertTrue(file.setReadable(false));
        // A user who can read every file (root) cannot run this case.
        assumeFalse(file.canRead());
        assertFails(
                file,
                "framebind-app: " + file.getPath() + ": framebindApp.manifest: cannot be read");
    }

    @Test
    public void failureMessageEscapesControlCharacters() {
        File file = new File("/a/framebind-app.properties");
        assertEquals(
                "framebind-app: /a/framebind-app.properties: app.x\\u000aINJECTED: unknown key",
                FailureMessage.of(file, "app.x\nINJECTED", "unknown key"));
    }

    @Test
    public void failureMessageHasOneForm() {
        File file = new File("/a/framebind-app.properties");
        assertEquals(
                "framebind-app: /a/framebind-app.properties: app.android.id: what is wrong",
                FailureMessage.of(file, "app.android.id", "what is wrong"));
    }

    /**
     * Copies fixture {@code name} to {@code <root>/app/framebind-app.properties}, and writes an
     * empty {@code <root>/Cargo.toml} when {@code withCargoToml}.
     */
    private File stage(String name, boolean withCargoToml) throws IOException {
        File root = folder.getRoot().getCanonicalFile();
        File app = new File(root, "app");
        Files.createDirectories(app.toPath());
        File manifest = new File(app, "framebind-app.properties");
        try (InputStream in =
                getClass().getResourceAsStream("/manifests/" + name + ".properties")) {
            if (in == null) {
                throw new IOException("no fixture " + name);
            }
            Files.copy(in, manifest.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
        // The Gradle root (app.android.project = ..) holds a settings file.
        Files.writeString(new File(root, "settings.gradle.kts").toPath(), "");
        if (withCargoToml) {
            Files.writeString(new File(root, "Cargo.toml").toPath(), "");
        }
        return manifest;
    }

    /** Asserts that reading {@code file} fails with exactly {@code expected}; returns it. */
    private static String assertFails(File file, String expected) {
        GradleException failure = assertThrows(GradleException.class, () -> AppManifest.read(file));
        assertEquals(expected, failure.getMessage());
        return failure.getMessage();
    }
}
