package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.junit.Assume.assumeFalse;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The plugin applied to a one-module Android project ({@link GradleFixture}): the manifest's
 * path, the application id, the NDK version and the module's {@code checkAppManifest}.
 */
public class FramebindAppPluginTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void applicationIdComesFromTheManifest() throws IOException {
        BuildResult result = fixture.runner("help").build();
        assertTrue(result.getOutput().contains("applicationId=dev.framebind.example\n"));
    }

    @Test
    public void checkAppManifestRunsOnRequest() throws IOException {
        // The packaging paths run each variant's own check (PackagingGuardsTest); the module's
        // task is for running the check by hand.
        BuildResult result = fixture.runner(":app:checkAppManifest").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkAppManifest").getOutcome());
    }

    @Test
    public void checkAppManifestIsUpToDateUntilAnInputChanges() throws IOException {
        assertEquals(TaskOutcome.SUCCESS, checkAppManifestOutcome());
        assertEquals(TaskOutcome.UP_TO_DATE, checkAppManifestOutcome());
        fixture.write("app/framebind-app.properties", GradleFixture.VALID_MANIFEST + "# edited\n");
        assertEquals(TaskOutcome.SUCCESS, checkAppManifestOutcome());
        fixture.write("Cargo.toml", "[workspace]\n");
        assertEquals(TaskOutcome.SUCCESS, checkAppManifestOutcome());
    }

    @Test
    public void deletedCargoTomlFailsTheNextCheck() throws IOException {
        assertEquals(TaskOutcome.SUCCESS, checkAppManifestOutcome());
        Files.delete(new File(fixture.root, "Cargo.toml").toPath());
        String output = fixture.runner(":app:checkAppManifest").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.manifest().getPath()
                                + ": app.rust.workspace: the folder holds no Cargo.toml"));
    }

    @Test
    public void applicationIdInTheBuildFileFails() throws IOException {
        fixture.writeAppBuildFile("defaultConfig { applicationId = \"dev.framebind.other\" }\n",
                "");
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": android.defaultConfig.applicationId: the application id comes"
                                + " from"
                                + " app.android.id in the app's manifest; remove this setting"));
        assertFalse(output, output.contains("dev.framebind.other"));
    }

    @Test
    public void manifestPathComesFromTheExtension() throws IOException {
        Files.delete(fixture.manifest().toPath());
        fixture.write(
                "app/config/app.properties",
                GradleFixture.VALID_MANIFEST
                        .replace("dev.framebind.example", "dev.framebind.example.custom")
                        .replace("= ..", "= ../.."));
        fixture.writeAppBuildFile("",
                "framebindApp { manifest.set(file(\"config/app.properties\")) }\n");
        BuildResult result = fixture.runner("help", ":app:checkAppManifest").build();
        assertTrue(result.getOutput().contains("applicationId=dev.framebind.example.custom\n"));
    }

    @Test
    public void missingManifestFailsTheBuild() throws IOException {
        Files.delete(fixture.manifest().toPath());
        assertConfigurationFails("framebindApp.manifest: no such file");
    }

    @Test
    public void unreadableManifestFailsTheBuild() throws IOException {
        assertTrue(fixture.manifest().setReadable(false));
        // A user who can read every file (root) cannot run this case.
        assumeFalse(fixture.manifest().canRead());
        try {
            assertConfigurationFails("framebindApp.manifest: cannot be read");
        } finally {
            assertTrue(fixture.manifest().setReadable(true));
        }
    }

    @Test
    public void badManifestFailsTheBuild() throws IOException {
        fixture.write("app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + "app.android.idd = x\n");
        assertConfigurationFails("app.android.idd: unknown key");
    }

    @Test
    public void ndkVersionSetByALaterFinalizeDslCallbackFails() throws IOException {
        fixture.writeAppBuildFile("",
                "androidComponents { finalizeDsl { it.ndkVersion = \"28.2.13676358\" } }\n");
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": ndkVersion: the framework builds with NDK 30.0.16248370"));
    }

    @Test
    public void ndkVersionDifferentFromTheFrameworksFails() throws IOException {
        fixture.writeAppBuildFile("ndkVersion = \"28.2.13676358\"\n", "");
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": ndkVersion: the framework builds with NDK 30.0.16248370"));
    }

    @Test
    public void dynamicFeaturesFail() throws IOException {
        // No check of the plugin covers a dynamic-feature module, so an app with one is refused.
        fixture.writeAppBuildFile("dynamicFeatures += \":feature\"\n", "");
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": android.dynamicFeatures: dynamic-feature modules are not"
                                + " supported: no check"
                                + " of the plugin covers them; remove this setting"));
    }

    private TaskOutcome checkAppManifestOutcome() {
        return fixture.runner(":app:checkAppManifest").build().task(
                ":app:checkAppManifest").getOutcome();
    }

    /** Asserts that configuring the build fails with the manifest's message {@code keyAndWhat}. */
    private void assertConfigurationFails(String keyAndWhat) {
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: " + fixture.manifest().getPath() + ": " + keyAndWhat));
    }
}
