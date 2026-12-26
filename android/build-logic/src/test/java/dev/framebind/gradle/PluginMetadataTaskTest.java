package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.stream.Stream;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * {@code generatePluginMetadataDebug} in a fixture build: what it writes from the manifest's
 * entries and the real {@code cargo metadata}, where it sits in the task graph, and its failures.
 * The generated test is not run here: TestKit's Gradle home holds no dependency cache, so a unit
 * test run (Kotlin, JUnit, android.jar) cannot resolve offline; {@code :gallery:testDebugUnitTest}
 * runs the gallery's generated test.
 */
public class PluginMetadataTaskTest {
    /** The fixture project and its Cargo workspace; JUnit deletes them after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String PLUGIN_METADATA =
            "\n[package.metadata.framebind]\nkind = \"plugin\"\nchannel = \"example.plugin\"\n"
                    + "sensitive = true\nmax-message = 4096\n";

    private static final String ENTRY =
            "plugin.example-plugin.module = :example-plugin\n"
                    + "plugin.example-plugin.class = dev.framebind.plugin.example.ExamplePlugin\n";

    private static final String JUNIT =
            "dependencies { testImplementation(\"junit:junit:4.13.2\") }\n";

    private GradleFixture fixture;

    @Before
    public void writeWorkspace() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
        fixture.writeCrate("example-app-android", "", "example-plugin");
        fixture.writeCrate("example-plugin", PLUGIN_METADATA);
        fixture.writeAppLibrary(GradleFixture.ENTRY_POINT_SOURCE);
    }

    /** The generated file, in whatever folder AGP gave the task's output. */
    private File generated(String name) throws IOException {
        File root = new File(fixture.app, "build/generated");
        if (!root.isDirectory()) {
            return new File(root, name + ".kt");
        }
        try (Stream<Path> files = Files.walk(root.toPath())) {
            return files.map(Path::toFile)
                    .filter(file -> file.getName().equals(name + ".kt"))
                    .findFirst()
                    .orElse(new File(root, name + ".kt"));
        }
    }

    private void declarePlugin(String after) throws IOException {
        fixture.write("app/framebind-app.properties", GradleFixture.VALID_MANIFEST + ENTRY);
        fixture.writeAppBuildFile("", after);
    }

    @Test
    public void theTaskWritesTheConstantsAndTheTest() throws IOException {
        declarePlugin(JUNIT);
        BuildResult result = fixture.runner(":app:generatePluginMetadataDebug").build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:generatePluginMetadataDebug").getOutcome());
        String metadata = Files.readString(generated("FramebindPluginMetadata").toPath());
        assertTrue(metadata, metadata.contains("package dev.framebind.example\n"));
        assertTrue(metadata, metadata.contains("    object ExamplePlugin {"));
        assertTrue(
                metadata,
                metadata.contains(
                        "const val CLASS: String ="
                                + " \"dev.framebind.plugin.example.ExamplePlugin\""));
        assertTrue(metadata, metadata.contains("const val CHANNEL: String = \"example.plugin\""));
        assertTrue(metadata, metadata.contains("const val SENSITIVE: Boolean = true"));
        assertTrue(metadata, metadata.contains("const val MAX_MESSAGE_BYTES: Int = 4096"));
        String test = Files.readString(generated("FramebindPluginMetadataTest").toPath());
        assertTrue(test, test.contains("fun ExamplePluginMatchesItsCrateMetadata()"));
        String check = Files.readString(generated("FramebindPluginMetadataCheck").toPath());
        assertTrue(check, check.contains("fun assertMatches("));
    }

    @Test
    public void theTaskNeedsTheListFromTheCheck() throws IOException {
        declarePlugin(JUNIT);
        String output =
                fixture.runner("--dry-run", ":app:generatePluginMetadataDebug").build().getOutput();
        int check = output.indexOf(":app:checkPluginList SKIPPED");
        int generate = output.indexOf(":app:generatePluginMetadataDebug SKIPPED");
        assertTrue(output, check >= 0 && generate > check);
    }

    @Test
    public void withoutJunitTheTaskFailsNamingTheEntry() throws IOException {
        declarePlugin("");
        String output =
                fixture.runner(":app:generatePluginMetadataDebug").buildAndFail().getOutput();
        File manifest = fixture.manifest();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + manifest.getPath()
                                + ": plugin.example-plugin: the generated metadata test needs"
                                + " testImplementation(\"junit:junit:4.13.2\") in :app"));
        assertFalse(generated("FramebindPluginMetadataTest").exists());
    }

    @Test
    public void noEntryWritesNothing() throws IOException {
        fixture.writeCrate("example-app-android", "");
        BuildResult result = fixture.runner(":app:generatePluginMetadataDebug").build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:generatePluginMetadataDebug").getOutcome());
        assertFalse(generated("FramebindPluginMetadata").exists());
        assertFalse(generated("FramebindPluginMetadataCheck").exists());
        assertFalse(generated("FramebindPluginMetadataTest").exists());
    }

    @Test
    public void aRerunAfterTheEntryGoesLeavesNoTest() throws IOException {
        declarePlugin(JUNIT);
        fixture.runner(":app:generatePluginMetadataDebug").build();
        assertTrue(generated("FramebindPluginMetadataTest").isFile());
        fixture.write("app/framebind-app.properties", GradleFixture.VALID_MANIFEST);
        fixture.writeCrate("example-app-android", "");
        fixture.runner(":app:generatePluginMetadataDebug").build();
        assertFalse(generated("FramebindPluginMetadata").exists());
        assertFalse(generated("FramebindPluginMetadataCheck").exists());
        assertFalse(generated("FramebindPluginMetadataTest").exists());
    }

    @Test
    public void onlyTheUnitTestsRunItNotThePackagingTasks() throws IOException {
        declarePlugin(JUNIT);
        String unitTests =
                fixture.runner("--dry-run", ":app:testDebugUnitTest").build().getOutput();
        assertTrue(unitTests, unitTests.contains(":app:generatePluginMetadataDebug SKIPPED"));
        for (String task : new String[] {"assembleDebug", "assembleRelease", "bundleRelease"}) {
            String output = fixture.runner("--dry-run", ":app:" + task).build().getOutput();
            assertFalse(task + "\n" + output, output.contains("generatePluginMetadata"));
        }
    }

    @Test
    public void theConfigurationCacheKeepsTheTask() throws IOException {
        declarePlugin(JUNIT);
        fixture.runner("--configuration-cache", ":app:generatePluginMetadataDebug").build();
        BuildResult second =
                fixture.runner("--configuration-cache", ":app:generatePluginMetadataDebug")
                        .build();
        assertTrue(second.getOutput(), second.getOutput().contains("Reusing configuration cache"));
        assertTrue(generated("FramebindPluginMetadata").isFile());
    }
}
