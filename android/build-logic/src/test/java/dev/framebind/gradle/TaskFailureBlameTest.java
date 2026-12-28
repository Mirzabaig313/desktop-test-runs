package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.testfixtures.ProjectBuilder;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * Runs the tasks' actions directly, since Gradle would make the output folders and find the NDK
 * first.
 */
public class TaskFailureBlameTest {
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String ENTRY_POINT = "Java_dev_framebind_host_RustBridge_nativeCreate";

    @Test
    public void aFailedAppManifestCheckLeavesNoPassedMarker() throws IOException {
        Project project = project();
        File manifest = folder.newFile("framebind-app.properties");
        Files.writeString(manifest.toPath(), "app.android.id = dev.framebind.example\n");
        File marker = folder.newFile("checkAppManifest-passed.txt");
        Files.writeString(marker.toPath(), "passed\n");
        CheckAppManifestTask task =
                project.getTasks().register("checkAppManifest", CheckAppManifestTask.class).get();
        task.getManifest().set(manifest);
        task.getPassedMarker().set(marker);
        assertThrows(GradleException.class, task::check);
        assertFalse(marker.exists());
    }

    @Test
    public void aPackagedLibraryMarkerThatCannotBeDeletedNamesTheMarker() throws IOException {
        // A folder that is not empty cannot be deleted as a file.
        File marker = folder.newFolder("marker");
        Files.writeString(new File(marker, "inside").toPath(), "x");
        CheckPackagedLibrariesTask task = packagedCheck(marker, ndkWith("llvm-readelf"));
        GradleException failure = assertThrows(GradleException.class, task::check);
        assertEquals(
                FailureMessage.of(marker, "passedMarker", "cannot be deleted"),
                failure.getMessage());
    }

    @Test
    public void aPackagedLibraryMarkerThatCannotBeWrittenNamesTheMarker() throws IOException {
        // In a folder that does not exist, deleting the marker succeeds and writing it fails.
        File marker = new File(folder.getRoot(), "missing/marker.txt");
        CheckPackagedLibrariesTask task = packagedCheck(marker, ndkWith("llvm-readelf"));
        GradleException failure = assertThrows(GradleException.class, task::check);
        assertEquals(
                FailureMessage.of(marker, "passedMarker", "cannot be written"),
                failure.getMessage());
    }

    @Test
    public void thePackagedLibraryCheckBlamesTheBuildFileForAMissingLlvmReadelf()
            throws IOException {
        File marker = new File(folder.getRoot(), "marker.txt");
        CheckPackagedLibrariesTask task = packagedCheck(marker, ndkWith("llvm-nm"));
        GradleException failure = assertThrows(GradleException.class, task::check);
        assertEquals(
                FailureMessage.of(
                        task.getBuildFile().get().getAsFile(),
                        "ndkVersion",
                        "no llvm-readelf under the NDK's toolchains/llvm/prebuilt/*/bin, which the"
                                + " build needs to check the library's alignment for 16 KB memory"
                                + " pages; install NDK "
                                + FramebindAppPlugin.NDK_VERSION),
                failure.getMessage());
    }

    @Test
    public void aRustLibraryOutputFolderThatCannotBeMadeNamesTheFolder() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.newFolder("fixture"));
        File out = new File(folder.newFile("blocker"), "debug");
        BuildRustLibraryTask task =
                project().getTasks().register("buildRust", BuildRustLibraryTask.class).get();
        task.getManifest().set(fixture.manifest());
        task.getOutputDir().set(out);
        GradleException failure = assertThrows(GradleException.class, task::build);
        assertEquals(FailureMessage.of(out, "outputDir", "cannot be made"), failure.getMessage());
    }

    @Test
    public void theNativeLibraryCheckBlamesTheBuildFileForAMissingLlvmNm() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.newFolder("fixture"));
        CheckNativeLibraryTask task =
                nativeCheck(fixture, ndkWith("llvm-readelf"), folder.newFolder("gate"));
        GradleException failure = assertThrows(GradleException.class, task::check);
        assertEquals(
                FailureMessage.of(
                        fixture.buildFile(),
                        "ndkVersion",
                        "no llvm-nm under the NDK's toolchains/llvm/prebuilt/*/bin, which the build"
                                + " needs to check the library's JNI entry point; install NDK "
                                + FramebindAppPlugin.NDK_VERSION),
                failure.getMessage());
    }

    @Test
    public void aNativeLibraryGateThatCannotBeMadeNamesTheGate() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.newFolder("fixture"));
        File ndk = folder.newFolder("ndk");
        writeTool(ndk, "llvm-nm", "0000000000001000 T " + ENTRY_POINT);
        writeTool(ndk, "llvm-readelf", "  LOAD 0x0 0x0 0x0 0x100 0x100 R E 0x4000");
        File gate = new File(folder.newFile("blocker"), "debug");
        CheckNativeLibraryTask task = nativeCheck(fixture, ndk, gate);
        File library =
                new File(
                        task.getLibraries().get().getAsFile(),
                        "x86_64/libexample_app_android.so");
        Files.createDirectories(library.getParentFile().toPath());
        Files.writeString(library.toPath(), "not read: the fake tools answer");
        GradleException failure = assertThrows(GradleException.class, task::check);
        assertEquals(FailureMessage.of(gate, "gate", "cannot be made"), failure.getMessage());
    }

    @Test
    public void aCheckEmptiesItsFailureOutputsWhenItStarts() throws IOException {
        File marker = new File(folder.getRoot(), "marker.txt");
        CheckPackagedLibrariesTask task = packagedCheck(marker, ndkWith("llvm-readelf"));
        File stale = new File(task.getFailureOutputs().get().getAsFile(), "llvm-readelf.txt");
        Files.createDirectories(stale.getParentFile().toPath());
        Files.writeString(stale.toPath(), "from an earlier run");
        task.check();
        assertFalse(stale.exists());
        assertTrue(marker.isFile());
    }

    @Test
    public void theNativeLibraryCheckEmptiesItsFailureOutputsWhenItStarts() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.newFolder("fixture"));
        CheckNativeLibraryTask task =
                nativeCheck(fixture, ndkWith("llvm-readelf"), folder.newFolder("gate"));
        File stale = staleFailureOutput(task.getFailureOutputs().get().getAsFile());
        // It fails later, at the missing llvm-nm.
        assertThrows(GradleException.class, task::check);
        assertFalse(stale.exists());
    }

    @Test
    public void thePluginListCheckEmptiesItsFailureOutputsWhenItStarts() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.newFolder("fixture"));
        Project project = project();
        CheckPluginListTask task =
                project.getTasks().register("checkPlugins", CheckPluginListTask.class).get();
        task.getManifest().set(fixture.manifest());
        task.getPluginList().set(new File(project.getProjectDir(), "plugins.txt"));
        task.getProjectFolder().set(project.getProjectDir());
        task.getFailureOutputs().set(new File(project.getProjectDir(), "failures"));
        File stale = staleFailureOutput(task.getFailureOutputs().get().getAsFile());
        task.check();
        assertFalse(stale.exists());
    }

    private static File staleFailureOutput(File folder) throws IOException {
        File stale = new File(folder, "cargo-metadata.txt");
        Files.createDirectories(folder.toPath());
        Files.writeString(stale.toPath(), "from an earlier run");
        return stale;
    }

    private Project project() throws IOException {
        return ProjectBuilder.builder().withProjectDir(folder.newFolder()).build();
    }

    /** The merged folder is empty, so no tool runs. */
    private CheckPackagedLibrariesTask packagedCheck(File marker, File ndk) throws IOException {
        Project project = project();
        CheckPackagedLibrariesTask task =
                project.getTasks()
                        .register("checkPackagedLibraries", CheckPackagedLibrariesTask.class)
                        .get();
        task.getBuildFile().set(new File(project.getProjectDir(), "build.gradle.kts"));
        task.getMergedLibraries().set(folder.newFolder("merged"));
        task.getTestApk().set(false);
        task.getVariantName().set("debug");
        task.getJniLibsFolders().set(List.of());
        task.getNdkDirectory().set(ndk);
        task.getPassedMarker().set(marker);
        task.getProjectFolder().set(project.getProjectDir());
        task.getFailureOutputs().set(new File(project.getProjectDir(), "failures"));
        return task;
    }

    private CheckNativeLibraryTask nativeCheck(GradleFixture fixture, File ndk, File gate)
            throws IOException {
        Project project = project();
        CheckNativeLibraryTask task =
                project.getTasks().register("checkNative", CheckNativeLibraryTask.class).get();
        task.getProjectFolder().set(project.getProjectDir());
        task.getFailureOutputs().set(new File(project.getProjectDir(), "failures"));
        task.getManifest().set(fixture.manifest());
        task.getBuildFile().set(fixture.buildFile());
        task.getLibraries().set(folder.newFolder("libraries"));
        task.getAbis().set(List.of("x86_64"));
        task.getNdkDirectory().set(ndk);
        task.getGate().set(gate);
        return task;
    }

    /** An NDK with one tool, a script that prints nothing. */
    private File ndkWith(String tool) throws IOException {
        File ndk = folder.newFolder("ndk");
        writeTool(ndk, tool, "");
        return ndk;
    }

    private static void writeTool(File ndk, String name, String output) throws IOException {
        File tool = new File(ndk, "toolchains/llvm/prebuilt/darwin-x86_64/bin/" + name);
        Files.createDirectories(tool.getParentFile().toPath());
        Files.writeString(tool.toPath(), "#!/bin/sh\nprintf '%s\\n' '" + output + "'\n");
        assertTrue(tool.setExecutable(true));
    }
}
