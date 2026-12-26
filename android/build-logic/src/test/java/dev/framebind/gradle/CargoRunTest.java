package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.time.Duration;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * Running {@code cargo metadata}: its arguments, its failures in the plugin's form, the bound on
 * its output and on its time. A shell script stands in for {@code cargo}.
 */
public class CargoRunTest {
    /** The fake executables and the workspace. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final File MANIFEST = new File("/ws/app/framebind-app.properties");
    private static final String PREFIX = "framebind-app: /ws/app/framebind-app.properties:"
            + " app.rust.workspace: ";
    private static final Duration LONG = Duration.ofSeconds(30);
    /** The error output a test run keeps: small, so a test can pass it. */
    private static final long ERROR_CAP = 500;
    private static final String FAILED_KEPT =
            "cargo metadata failed; its output is in failures/cargo-metadata.txt";
    private static final String FAILED = FAILED_KEPT + " (--stacktrace shows its first error line)";
    private static final String STALE_LOCK =
            "Cargo.lock does not match the workspace's Cargo.toml files, and the build never"
                    + " rewrites it;"
                    + " update it with cargo (cargo update --workspace in that folder), review the"
                    + " change, then"
                    + " build again";
    private static final String MISSING_CRATE =
            "a crate the workspace needs is not in the local registry, and the build never"
                    + " downloads;"
                    + " run cargo fetch --locked in that folder, then build again";

    @Test
    public void passesTheArgumentsThatKeepTheLockAndTheNetworkUntouched() throws IOException {
        File cargo = fakeCargo("printf '%s\\n' \"$@\"");
        assertEquals("metadata\n--format-version\n1\n--locked\n--offline\n", run(cargo, LONG,
                1000));
    }

    @Test
    public void rustupMayNotInstallAToolchainDuringTheRun() throws IOException {
        // The rustup shim reads RUSTUP_AUTO_INSTALL (rustup 1.29.3): 0 refuses a missing toolchain.
        File cargo = fakeCargo("printf '%s' \"${RUSTUP_AUTO_INSTALL-unset}\"");
        assertEquals("0", run(cargo, LONG, 1000));
    }

    @Test
    public void aStaleLockFileSaysWhatToRun() throws IOException {
        // The wording of cargo 1.99.0 and 1.100.0, checked 2026-11-19, and 1.100.1, 2026-12-14.
        assertFailure(
                stderrThenFail(
                        "error: cannot update the lock file /ws/Cargo.lock because --locked was"
                                + " passed to prevent"
                                + " this",
                        "help: to generate the lock file without accessing the network, remove the"
                                + " --locked flag"
                                + " and use --offline instead."),
                STALE_LOCK);
    }

    @Test
    public void aStaleLockFileInOlderWordingSaysWhatToRun() throws IOException {
        assertFailure(
                stderrThenFail(
                        "error: the lock file /ws/Cargo.lock needs to be updated but --locked was"
                                + " passed to prevent"
                                + " this"),
                STALE_LOCK);
    }

    @Test
    public void aCrateMissingFromTheLocalRegistrySaysWhatToRun() throws IOException {
        // cargo 1.99.0, 1.100.0 and 1.100.1, a crate the index does not have.
        assertFailure(
                stderrThenFail(
                        "error: no matching package named `x` found",
                        "location searched: crates.io index",
                        "note: offline mode (via `--offline`) can sometimes cause surprising"
                                + " resolution failures"),
                MISSING_CRATE);
    }

    @Test
    public void aLockedCrateNotDownloadedSaysWhatToRun() throws IOException {
        // cargo 1.99.0, 1.100.0 and 1.100.1, a crate in Cargo.lock whose source is not
        // downloaded: a fresh checkout.
        assertFailure(
                stderrThenFail(
                        "error: failed to download `arrayvec v0.7.1`",
                        "",
                        "Caused by:",
                        "  attempting to make an HTTP request, but --offline was specified"),
                MISSING_CRATE);
    }

    @Test
    public void aGitDependencyOfflineSaysWhatToRun() throws IOException {
        // cargo 1.99.0, 1.100.0 and 1.100.1, a git dependency not checked out.
        assertFailure(
                stderrThenFail(
                        "error: failed to get `x` as a dependency of package `a v0.1.0 (/ws/a)`",
                        "Caused by:",
                        "  can't checkout from 'https://example.invalid/x': you are in the offline"
                                + " mode (--offline)"),
                MISSING_CRATE);
    }

    @Test
    public void anErrorThatOnlyNamesTheOfflineFlagRepeatsItsLine() throws IOException {
        assertFailure(
                stderrThenFail("error: unexpected argument '--offline' found"),
                FAILED,
                "error: unexpected argument '--offline' found");
    }

    @Test
    public void realCargoWithAGitDependencyOfflineSaysWhatToRun() throws IOException {
        File workspace = folder.newFolder();
        writeCrate(workspace, "[dependencies]\nx = { git = \"https://example.invalid/x\" }\n");
        assertRealFailure(workspace, MISSING_CRATE);
    }

    @Test
    public void realCargoWithACrateNoRegistryHasSaysWhatToRun() throws IOException {
        File workspace = folder.newFolder();
        writeCrate(workspace, "[dependencies]\nframebind-no-such-crate-xq = \"1\"\n");
        assertRealFailure(workspace, MISSING_CRATE);
    }

    @Test
    public void aFailureWithNoErrorOutputSaysSo() throws IOException {
        GradleException failure =
                assertThrows(GradleException.class, () -> run(fakeCargo("exit 101"), LONG, 1000));
        // No error line: the message points at no first line.
        assertEquals(PREFIX + FAILED_KEPT, failure.getMessage());
        assertNull(failure.getCause());
    }

    @Test
    public void anErrorOutputPastTheCapFails() throws IOException {
        File cargo = fakeCargo("printf 'error: %02000d' 0 >&2; exit 101");
        assertFailure(
                cargo,
                "cargo metadata printed an error output of more than 500 bytes; its output is in"
                        + " failures/cargo-metadata.txt (--stacktrace shows its first error line)",
                "error: " + "0".repeat(CargoRun.MAX_ERROR_LINE - "error: ".length()));
        // The cut error output is kept as a failed run's is.
        assertTrue(
                Files.readString(new File(folder.getRoot(), "failures/cargo-metadata.txt").toPath())
                        .endsWith("\n(cut)\noutput:\n"));
    }

    @Test
    public void anotherFailureRepeatsItsFirstErrorLine() throws IOException {
        File cargo = fakeCargo(
                "echo '    Updating' >&2; echo 'error: failed to parse manifest' >&2; exit 101");
        assertFailure(cargo, FAILED, "error: failed to parse manifest");
        assertEquals(
                "error output:\n    Updating\nerror: failed to parse manifest\n\noutput:\n",
                Files.readString(
                        new File(folder.getRoot(), "failures/cargo-metadata.txt").toPath()));
    }

    @Test
    public void aLongErrorLineIsCut() throws IOException {
        File cargo = fakeCargo("printf 'error: %0400d\\n' 0 >&2; exit 101");
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
        assertEquals(PREFIX + FAILED, failure.getMessage());
        assertEquals(CargoRun.MAX_ERROR_LINE, failure.getCause().getMessage().length());
    }

    @Test
    public void aCutInsideAnEscapeKeepsTheWholeEscape() {
        String kept = "x".repeat(CargoRun.MAX_ERROR_LINE - 1);
        assertEquals(kept + "\\u202e", CargoRun.firstErrorLine(kept + "\u202eyyy\n"));
    }

    @Test
    public void aCutInsideASurrogatePairDropsTheWholePair() {
        String kept = "x".repeat(CargoRun.MAX_ERROR_LINE - 1);
        String pair = new String(Character.toChars(0x1D400));
        assertEquals(kept, CargoRun.firstErrorLine(kept + pair + "\n"));
    }

    @Test
    public void aCargoThatCannotStartFails() throws IOException {
        File cargo = folder.newFile("cargo");
        assertFailure(cargo, "cargo could not be started");
    }

    @Test
    public void anInterruptedRunFails() throws IOException {
        File cargo = fakeCargo("exec sleep 60");
        Thread.currentThread().interrupt();
        try {
            GradleException failure =
                    assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
            assertEquals(PREFIX + "cargo metadata was interrupted", failure.getMessage());
            // The run keeps the interrupt for the caller.
            assertTrue(Thread.currentThread().isInterrupted());
        } finally {
            Thread.interrupted();
        }
    }

    @Test
    public void aRunPastTheTimeLimitFails() throws IOException {
        File cargo = fakeCargo("exec sleep 20");
        GradleException failure =
                assertThrows(GradleException.class, () -> run(cargo, Duration.ofSeconds(5), 1000));
        assertEquals(PREFIX + "cargo metadata did not finish in 5 seconds", failure.getMessage());
    }

    @Test
    public void aRunWaitingOnCargosLockSaysSo() throws IOException {
        File cargo = fakeCargo(
                "echo '    Blocking waiting for file lock on package cache' >&2; exec sleep 20");
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo,
                Duration.ofSeconds(5), 1000));
        assertEquals(
                PREFIX
                        + "cargo metadata did not finish in 5 seconds; it was waiting for Cargo's"
                        + " lock, which another"
                        + " cargo run holds",
                failure.getMessage());
    }

    @Test
    public void outputPastTheCapFails() throws IOException {
        File cargo = fakeCargo("printf '%02000d' 0");
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
        assertEquals(PREFIX + "cargo metadata printed more than 1000 bytes", failure.getMessage());
    }

    @Test
    public void outputPastTheCapStopsCargoWhileItRuns() throws IOException {
        // Cargo would sleep past the time limit: only the cap ends it early.
        File cargo = fakeCargo("printf '%02000d' 0; exec sleep 60");
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
        assertEquals(PREFIX + "cargo metadata printed more than 1000 bytes", failure.getMessage());
    }

    @Test
    public void outputThatIsNotUtf8SaysSo() throws IOException {
        assertFailure(fakeCargo("printf 'a\\377'"),
                "cargo metadata printed output that is not UTF-8");
    }

    @Test
    public void anErrorOutputThatIsNotUtf8IsQuotedWithAReplacementCharacter() throws IOException {
        assertFailure(fakeCargo("printf 'error: bad \\377 byte\\n' >&2; exit 101"),
                FAILED, "error: bad \ufffd byte");
    }

    @Test
    public void theCapIsWellAboveTheRealOutputs() {
        // The real outputs: 470 KB (framebind/) and 615 KB (an app), 2026-11-18. The cap is 16
        // MiB (review N-4), about 27 times the larger one; the factor here was 100 at 64 MiB.
        assertTrue(CargoRun.MAX_OUTPUT_BYTES >= 20L * 615_216);
    }

    @Test
    public void onlyTheStartOfTheErrorOutputIsKept() {
        // Only the first error line is quoted and only the lock wait is searched for.
        assertEquals(64 * 1024, CargoRun.LIMITS.maxErrorBytes());
        assertEquals(CargoRun.MAX_OUTPUT_BYTES, CargoRun.LIMITS.maxOutputBytes());
        assertEquals(CargoRun.TIMEOUT, CargoRun.LIMITS.timeout());
    }

    @Test
    public void theCapFitsADefaultGradleDaemon() {
        // The output is read whole into a String, then parsed: a 64 MiB read could exhaust a
        // daemon's default heap.
        assertTrue(CargoRun.MAX_OUTPUT_BYTES <= 16L * 1024 * 1024);
    }

    private String run(File cargo, Duration timeout, long maxBytes) throws IOException {
        return CargoRun.metadata(
                MANIFEST,
                cargo,
                folder.newFolder(),
                new BoundedProcess.Limits(timeout, maxBytes, ERROR_CAP),
                failures());
    }

    /** Where the cases keep a failed run's output: {@code failures/} in the case's folder. */
    private FailureOutput failures() {
        return new FailureOutput(new File(folder.getRoot(), "failures"), folder.getRoot());
    }

    /**
     * The failure's message is {@code what} and its cause's is {@code cause}: the error line the
     * message does not repeat.
     */
    private void assertFailure(File cargo, String what, String cause) {
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
        assertEquals(PREFIX + what, failure.getMessage());
        assertEquals(cause, failure.getCause().getMessage());
        assertFalse(failure.getMessage(), failure.getMessage().contains(cause));
    }

    private void assertFailure(File cargo, String what) {
        GradleException failure = assertThrows(GradleException.class, () -> run(cargo, LONG, 1000));
        assertEquals(PREFIX + what, failure.getMessage());
    }

    private void assertRealFailure(File workspace, String what) throws IOException {
        File cargo = Executables.cargo(MANIFEST);
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> CargoRun.metadata(MANIFEST, cargo, workspace,
                                new BoundedProcess.Limits(LONG, 1_000_000, ERROR_CAP),
                                failures()));
        assertEquals(PREFIX + what, failure.getMessage());
    }

    /** A one-crate workspace with no lock file; {@code dependencies} is its dependency table. */
    private static void writeCrate(File workspace, String dependencies) throws IOException {
        Files.writeString(
                new File(workspace, "Cargo.toml").toPath(),
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition ="
                        + " \"2021\"\n\n[workspace]\n\n"
                        + dependencies);
        File src = new File(workspace, "src");
        assertTrue(src.mkdir());
        Files.writeString(new File(src, "lib.rs").toPath(), "");
    }

    /** A fake cargo that prints {@code lines} to its error stream and exits with cargo's 101. */
    private File stderrThenFail(String... lines) throws IOException {
        StringBuilder body = new StringBuilder();
        for (String line : lines) {
            body.append("printf '%s\\n' \"").append(line.replace("`", "\\`")).append("\" >&2\n");
        }
        return fakeCargo(body + "exit 101");
    }

    private File fakeCargo(String body) throws IOException {
        File cargo = new File(folder.newFolder(), "cargo");
        Files.writeString(cargo.toPath(), "#!/bin/sh\n" + body + "\n");
        assertTrue(cargo.setExecutable(true));
        return cargo;
    }
}
