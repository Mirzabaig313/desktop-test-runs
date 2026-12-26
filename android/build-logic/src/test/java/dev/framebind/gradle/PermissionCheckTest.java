package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.Set;
import java.util.SortedSet;
import java.util.TreeSet;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** The merged manifest's permissions read safely, and the diff against the manifest's keys. */
public class PermissionCheckTest {
    /** Where each case's merged manifest is copied. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private final File appManifest = new File("/a/app/framebind-app.properties");
    private static final File LOGS = new File("/a/app/build/outputs/logs");

    @Test
    public void requestedPermissionsAreReadFromEveryRequestTag() throws IOException {
        // The declared <permission> is not among them: declaring one grants the app nothing.
        assertEquals(
                new TreeSet<>(
                        List.of(
                                "android.permission.CAMERA",
                                "android.permission.INTERNET",
                                "android.permission.RECORD_AUDIO")),
                SafeXml.requestedPermissions(merged("camera")));
    }

    @Test
    public void requestWithoutANameFails() throws IOException {
        File merged = merged("no-name");
        GradleException failure =
                assertThrows(GradleException.class, () -> SafeXml.requestedPermissions(merged));
        assertEquals(
                "framebind-app: "
                        + merged.getPath()
                        + ": uses-permission-sdk-m: an element has no android:name",
                failure.getMessage());
    }

    @Test
    public void aParseFailurePrintsNothing() throws IOException {
        File merged = merged("doctype");
        PrintStream standardError = System.err;
        ByteArrayOutputStream printed = new ByteArrayOutputStream();
        System.setErr(new PrintStream(printed, true, StandardCharsets.UTF_8));
        try {
            assertThrows(GradleException.class, () -> SafeXml.requestedPermissions(merged));
        } finally {
            System.setErr(standardError);
        }
        assertEquals("", printed.toString(StandardCharsets.UTF_8));
    }

    @Test
    public void unlistedPermissionFails() {
        SortedSet<String> requested = new TreeSet<>(List.of("android.permission.CAMERA"));
        assertEquals(
                List.of(
                        "framebind-app: /a/app/framebind-app.properties:"
                                + " permission.android.permission.CAMERA: requested by the merged"
                                + " manifest"
                                + " but not listed. Remove it from the module that declares it, or"
                                + " list it"
                                + " after review; the merge report in /a/app/build/outputs/logs"
                                + " names the"
                                + " manifest that declared it"),
                CheckPermissionsTask.unlistedPermissions(appManifest, requested, Set.of(), LOGS));
    }

    @Test
    public void aLongPermissionNameIsCutAndEscapedInTheKey() {
        // The name comes from a library's manifest: cut as a component's name is, then escaped.
        String name = "a\n" + "b".repeat(MergedManifestRules.MAX_NAME_SHOWN);
        String shown = "a\\u000a" + "b".repeat(MergedManifestRules.MAX_NAME_SHOWN - 2) + "...";
        List<String> lines =
                CheckPermissionsTask.unlistedPermissions(appManifest, new TreeSet<>(List.of(name)),
                        Set.of(), LOGS);
        assertEquals(1, lines.size());
        assertTrue(lines.get(0), lines.get(0).contains(": permission." + shown + ": requested by"));
    }

    @Test
    public void listedPermissionPasses() {
        SortedSet<String> requested = new TreeSet<>(List.of("android.permission.CAMERA"));
        assertTrue(
                CheckPermissionsTask.unlistedPermissions(
                                appManifest, requested, Set.of("android.permission.CAMERA"), LOGS)
                        .isEmpty());
    }

    @Test
    public void eachUnlistedPermissionIsOneLine() {
        SortedSet<String> requested =
                new TreeSet<>(List.of("android.permission.CAMERA", "android.permission.INTERNET"));
        List<String> lines =
                CheckPermissionsTask.unlistedPermissions(
                        appManifest, requested, Set.of("android.permission.INTERNET"), LOGS);
        assertEquals(1, lines.size());
        assertTrue(lines.get(0).contains(": permission.android.permission.CAMERA: "));
    }

    @Test
    public void doctypeIsRefused() throws IOException {
        File merged = merged("doctype");
        GradleException failure =
                assertThrows(GradleException.class, () -> SafeXml.requestedPermissions(merged));
        assertEquals(
                "framebind-app: "
                        + merged.getPath()
                        + ": AndroidManifest.xml: cannot be parsed (a DOCTYPE or malformed XML is"
                        + " refused)",
                failure.getMessage());
    }

    private File merged(String name) throws IOException {
        File file = new File(folder.getRoot().getCanonicalFile(), name + ".xml");
        try (InputStream in = getClass().getResourceAsStream(
                "/merged-manifests/" + name + ".xml")) {
            if (in == null) {
                throw new IOException("no fixture " + name);
            }
            Files.copy(in, file.toPath());
        }
        return file;
    }
}
