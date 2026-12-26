package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * {@code checkNativeLibrary<Variant>} on a real library: one that exports the marker of
 * {@code app!(.., zero_on_free = off)} builds only with {@code security.off.zero-on-free} in the
 * manifest, and the key is refused without the marker. A library with neither is every other
 * case of {@link NativeLibraryBuildTest}. Each case builds the fixture's tiny crate for
 * {@code x86_64}.
 */
public class SecurityOptOutBuildTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String X86_64 = "-Pframebind.abis=x86_64";
    private static final String KEY = "security.off.zero-on-free";
    private static final String MARKER_SOURCE =
            "#[no_mangle]\npub extern \"C\" fn __framebind_zero_on_free_off() {}\n";
    private static final String TURNED_OFF_BY =
            "framebind_android::app!(.., zero_on_free = off)";

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    private File library() {
        return new File(fixture.app, "build/jniLibs/debug/x86_64/libexample_app_android.so");
    }

    private void acknowledge() throws IOException {
        fixture.write(
                "app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + KEY + " = the fixture tests the opt-out\n");
    }

    @Test
    public void theMarkerWithTheKeyBuilds() throws IOException {
        fixture.writeAppLibrary(GradleFixture.ENTRY_POINT_SOURCE + MARKER_SOURCE);
        acknowledge();
        BuildResult result = fixture.runner(":app:checkNativeLibraryDebug", X86_64).build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkNativeLibraryDebug").getOutcome());
    }

    @Test
    public void theMarkerWithoutTheKeyFailsBeforeTheJniLibsAreMerged() throws IOException {
        fixture.writeAppLibrary(GradleFixture.ENTRY_POINT_SOURCE + MARKER_SOURCE);
        BuildResult result = fixture.runner(":app:mergeDebugJniLibFolders", X86_64).buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(),
                                        KEY,
                                        library().getPath()
                                                + " is built with "
                                                + TURNED_OFF_BY
                                                + ", so freed memory is not zeroed; set this key"
                                                + " to the reason to acknowledge it")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkNativeLibraryDebug").getOutcome());
        assertNull(result.task(":app:mergeDebugJniLibFolders"));
    }

    @Test
    public void theKeyWithoutTheMarkerFails() throws IOException {
        acknowledge();
        BuildResult result = fixture.runner(":app:checkNativeLibraryDebug", X86_64).buildAndFail();
        String output = result.getOutput();
        assertTrue(
                output,
                output.contains(
                        FailureMessage.of(
                                fixture.manifest(),
                                KEY,
                                library().getPath()
                                        + " is not built with "
                                        + TURNED_OFF_BY
                                        + "; remove the key")));
        // The failure names the key, never its value (guideline 76).
        assertFalse(output, output.contains("the fixture tests the opt-out"));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkNativeLibraryDebug").getOutcome());
    }
}
