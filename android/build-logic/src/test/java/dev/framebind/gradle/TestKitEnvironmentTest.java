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
 * A TestKit build must not get the developer's own variables ({@link
 * GradleFixture#TESTKIT_ENVIRONMENT}). No assertion prints a log line or a value.
 */
public class TestKitEnvironmentTest {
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
        // Unique to this run, so no earlier log holds it.
        String marker =
                MARKER
                        + "_"
                        + UUID.randomUUID().toString().replace("-", "").toUpperCase(Locale.ROOT);
        File bin = fixture.fakeCargo(List.of("PATH", marker));
        // Does not exist, so it is harmless in PATH, and unique to this run.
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

    /** Whether a log holds {@code text} in the part written after {@code before} was taken. */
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

    // A log can hold bytes of any encoding. The texts looked for are ASCII.
    private static String read(Path log) throws IOException {
        return new String(Files.readAllBytes(log), StandardCharsets.ISO_8859_1);
    }

    /** TestKit's own choice of folder. */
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
