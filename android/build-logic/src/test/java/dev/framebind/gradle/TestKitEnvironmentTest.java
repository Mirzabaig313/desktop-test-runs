package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.stream.Stream;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * A TestKit build gets only {@link GradleFixture#TESTKIT_ENVIRONMENT} from the test's environment:
 * Gradle lists the names of every build's variables in its daemon log, and the build passes its
 * own variables, values included, to cargo. Every assertion counts or names; none prints a log
 * line or a value.
 */
public class TestKitEnvironmentTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String MARKER = "FRAMEBIND_TESTKIT_MARKER";

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void everyRunnerGetsOnlyTheAllowedNames() {
        Map<String, String> source = new HashMap<>(Map.of("PATH", "/usr/bin", MARKER, "x"));
        source.put("SAMPLE_SECRET", "x");
        assertEquals(Map.of("PATH", "/usr/bin"), GradleFixture.environment(source));
        Map<String, String> runner = fixture.runner().getEnvironment();
        assertNotNull("a runner given no environment inherits the whole of the test's", runner);
        assertEquals(
                "names outside the list",
                0,
                runner.keySet().stream()
                        .filter(name -> !GradleFixture.TESTKIT_ENVIRONMENT.contains(name))
                        .count());
        assertNotNull(GradleFixture.testKit().getEnvironment());
    }

    @Test
    public void aMarkerReachesNoDaemonLogOrCargo() throws IOException {
        // A name unique to this run, so no earlier log holds it. Gradle's daemon log lists the
        // names of a build's variables; cargo's record holds names and values.
        String marker =
                MARKER
                        + "_"
                        + UUID.randomUUID().toString().replace("-", "").toUpperCase(Locale.ROOT);
        File bin = fixture.fakeCargo(List.of("PATH", marker));
        // An absolute folder that does not exist: harmless in PATH, and unique to this run.
        String token = "/framebind-path-" + UUID.randomUUID();
        Map<String, String> source = new HashMap<>();
        for (String name : GradleFixture.TESTKIT_ENVIRONMENT) {
            String value = System.getenv(name);
            if (value != null) {
                source.put(name, value);
            }
        }
        source.put(
                "PATH",
                bin + File.pathSeparator + System.getenv("PATH") + File.pathSeparator + token);
        source.put(marker, "x");
        Map<Path, Long> before = sizes(daemonLogs());
        fixture.runner(":app:buildRustLibraryDebug", "-Pframebind.abis=x86_64")
                .withEnvironment(GradleFixture.environment(source))
                .build();
        List<Path> logs = daemonLogs();
        assertTrue(
                "no daemon log under " + daemonFolder() + " gained this run's list of variables ("
                        + logs.size() + " logs)",
                gainedText(logs, before, "Configuring env variables"));
        assertEquals("TestKit daemon logs that name the marker", 0, count(logs, marker));
        List<String> record = Files.readAllLines(bin.toPath().resolve("env-ndk.txt"));
        assertTrue("cargo's record is this run's", record.stream().anyMatch(
                line -> line.startsWith("PATH=") && line.contains(token)));
        assertFalse("the marker reached cargo", record.stream().anyMatch(
                line -> line.startsWith(marker + "=")));
    }

    /** The TestKit daemons' logs: {@code <TestKit folder>/test-kit-daemon/<version>/*.log}. */
    private static List<Path> daemonLogs() throws IOException {
        Path daemons = daemonFolder();
        if (!Files.isDirectory(daemons)) {
            return List.of();
        }
        try (Stream<Path> files = Files.walk(daemons, 2)) {
            return files.filter(file -> file.getFileName().toString().endsWith(".log")).toList();
        }
    }

    private static Map<Path, Long> sizes(List<Path> logs) throws IOException {
        Map<Path, Long> sizes = new HashMap<>();
        for (Path log : logs) {
            sizes.put(log, Files.size(log));
        }
        return sizes;
    }

    /** Whether a log written after {@code before} was taken holds {@code text} in its new part. */
    private static boolean gainedText(List<Path> logs, Map<Path, Long> before, String text)
            throws IOException {
        for (Path log : logs) {
            String all = read(log);
            int from = (int) Math.min(before.getOrDefault(log, 0L), all.length());
            if (all.indexOf(text, from) >= 0) {
                return true;
            }
        }
        return false;
    }

    // Logs hold bytes of any encoding; the searched texts are ASCII, one byte a character.
    private static String read(Path log) throws IOException {
        return new String(Files.readAllBytes(log), StandardCharsets.ISO_8859_1);
    }

    /**
     * {@code <TestKit folder>/test-kit-daemon}, the folder TestKit picks: {@code
     * org.gradle.testkit.dir}, else {@code .gradle-test-kit} in the test worker's temporary folder
     * ({@code org.gradle.internal.worker.tmpdir}, else {@code java.io.tmpdir}).
     */
    private static Path daemonFolder() {
        String set = System.getProperty("org.gradle.testkit.dir");
        if (set != null) {
            return Path.of(set, "test-kit-daemon");
        }
        String worker = System.getProperty("org.gradle.internal.worker.tmpdir");
        String tmp = worker != null ? worker : System.getProperty("java.io.tmpdir");
        return Path.of(tmp, ".gradle-test-kit", "test-kit-daemon");
    }

    private static long count(List<Path> logs, String text) throws IOException {
        long found = 0;
        for (Path log : logs) {
            if (read(log).contains(text)) {
                found++;
            }
        }
        return found;
    }
}
