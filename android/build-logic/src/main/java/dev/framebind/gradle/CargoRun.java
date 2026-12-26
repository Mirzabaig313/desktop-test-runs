package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.List;
import org.gradle.api.GradleException;

/**
 * Runs {@code cargo metadata --format-version 1 --locked --offline}: it never rewrites
 * {@code Cargo.lock} and never downloads. A {@code ProcessBuilder}, not Gradle's
 * {@code ExecOperations}, because only it can bound the time: a run can wait on Cargo's lock
 * while another cargo run holds it.
 */
final class CargoRun {
    /** Long enough to wait for Cargo's lock behind a full build of the framework. */
    static final Duration TIMEOUT = Duration.ofMinutes(30);

    /**
     * The most output read: 16 MiB, read whole into memory, so it stays well inside a default
     * Gradle daemon's heap. The real outputs are 470 KB (framebind/) and 615 KB (the first-party
     * workspace), 2026-11-18; the bound also bounds how deep the JSON can nest.
     */
    static final long MAX_OUTPUT_BYTES = 16L * 1024 * 1024;

    /**
     * The bounds of one {@code cargo metadata} run: {@link #TIMEOUT}, {@link #MAX_OUTPUT_BYTES}
     * and {@link BoundedProcess#MAX_ERROR_BYTES} of error output.
     */
    static final BoundedProcess.Limits LIMITS =
            new BoundedProcess.Limits(TIMEOUT, MAX_OUTPUT_BYTES, BoundedProcess.MAX_ERROR_BYTES);

    /** The longest part of cargo's error line a message repeats. */
    static final int MAX_ERROR_LINE = 300;

    private static final String LOCK_WAIT = "Blocking waiting for file lock";

    /** The name of the file a failed run's output is kept in ({@link FailureOutput#keep}). */
    private static final String KEPT_NAME = "cargo-metadata";

    private CargoRun() {}

    /**
     * Runs {@code cargo metadata} in {@code workspace} and returns what it printed. The output is
     * read while cargo runs ({@link BoundedProcess}), so a run that prints past the output cap
     * of {@code limits} is stopped then, not at its time limit.
     *
     * @param manifest the app's manifest, named in a failure
     * @param cargo the absolute path of {@code cargo}
     * @param workspace the Cargo workspace's folder
     * @param limits the time, the most output read and the most error output kept
     * @param failures where a failed run's output is kept
     * @return the output, UTF-8
     * @throws GradleException naming the manifest and {@code app.rust.workspace} when the run fails
     */
    static String metadata(
            File manifest,
            File cargo,
            File workspace,
            BoundedProcess.Limits limits,
            FailureOutput failures) {
        ProcessBuilder builder =
                new ProcessBuilder(
                                List.of(
                                        cargo.getPath(),
                                        "metadata",
                                        "--format-version",
                                        "1",
                                        "--locked",
                                        "--offline"))
                        .directory(workspace);
        Executables.removeInheritedBuildFlags(builder.environment());
        builder.environment().putAll(Executables.cargoEnvironment(cargo));
        Process process;
        try {
            process = builder.start();
        } catch (IOException e) {
            throw failure(manifest, "cargo could not be started", e);
        }
        BoundedProcess.Result result;
        try {
            result = BoundedProcess.run(process, limits);
        } catch (IOException e) {
            // No test reaches this: reading a pipe the JVM opened fails only on a broken system;
            // BoundedProcessTest covers that run() then throws and kills the tool.
            throw failure(manifest, "cargo metadata's output cannot be read", e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw failure(manifest, "cargo metadata was interrupted", e);
        }
        return output(manifest, result, limits, failures);
    }

    /** The output of a run that ended, or the failure its ending calls for. */
    private static String output(
            File manifest,
            BoundedProcess.Result result,
            BoundedProcess.Limits limits,
            FailureOutput failures) {
        // A cut error output is decoded too: its start is what a message quotes or searches.
        String stderr = new String(result.errorStart(), StandardCharsets.UTF_8);
        if (result.ending() == BoundedProcess.Ending.TIMED_OUT) {
            String what =
                    "cargo metadata did not finish in "
                            + limits.timeout().toSeconds()
                            + " seconds";
            if (stderr.contains(LOCK_WAIT)) {
                what += "; it was waiting for Cargo's lock, which another cargo run holds";
            }
            throw failure(manifest, what, null);
        }
        if (result.ending() == BoundedProcess.Ending.OUTPUT_PAST_CAP) {
            throw failure(
                    manifest,
                    "cargo metadata printed more than " + limits.maxOutputBytes() + " bytes",
                    null);
        }
        if (result.exitCode() != 0) {
            if (result.errorCut()) {
                throw failures.failed(
                        manifest,
                        AppManifest.RUST_WORKSPACE,
                        KEPT_NAME,
                        "cargo metadata printed an error output of more than "
                                + limits.maxErrorBytes()
                                + " bytes",
                        result);
            }
            throw cargoFailed(manifest, result, failures);
        }
        try {
            return BoundedProcess.utf8(result.output());
        } catch (CharacterCodingException e) {
            throw failure(manifest, "cargo metadata printed output that is not UTF-8", e);
        }
    }

    private static GradleException failure(File manifest, String what, Exception cause) {
        return new GradleException(
                FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, what), cause);
    }

    /**
     * The failure for a run that exited with an error and whose error output was not cut. A stale
     * lock file and a crate missing from the local registry get a message that says what to run
     * and keep no file; any other failure keeps the run's output ({@link FailureOutput#failed}),
     * and its first line that starts with {@code error} (else its first line that is not blank),
     * cut to {@link #MAX_ERROR_LINE} UTF-16 units and escaped, is the cause, shown with
     * {@code --stacktrace}. No message quotes cargo's output (rule 76).
     *
     * @param manifest the app's manifest, named in the message
     * @param result the run
     * @param failures where the run's output is kept
     * @return the failure, to throw
     */
    static GradleException cargoFailed(
            File manifest, BoundedProcess.Result result, FailureOutput failures) {
        String stderr = new String(result.errorStart(), StandardCharsets.UTF_8);
        if (isStaleLock(stderr)) {
            return failure(
                    manifest,
                    "Cargo.lock does not match the workspace's Cargo.toml files, and the build"
                            + " never rewrites it; update it with cargo (cargo update --workspace"
                            + " in that folder), review the change, then build again",
                    null);
        }
        if (isMissingCrate(stderr)) {
            return failure(
                    manifest,
                    "a crate the workspace needs is not in the local registry, and the build"
                            + " never downloads; run cargo fetch --locked in that folder, then"
                            + " build again",
                    null);
        }
        return failures.failed(
                manifest, AppManifest.RUST_WORKSPACE, KEPT_NAME, "cargo metadata failed", result);
    }

    /**
     * Cargo's wording: 1.99.0 to 1.101.0 say "because --locked was passed", older ones
     * "but --locked was passed".
     */
    private static boolean isStaleLock(String stderr) {
        return stderr.contains("--locked was passed");
    }

    /**
     * The three wordings of cargo 1.99.0, 1.100.0, 1.100.1 and 1.101.0, the same in all (the last
     * checked 2026-12-26): a crate the index lacks ("no matching package", with a
     * note on "offline mode"), a git source not checked out ("you are in the offline mode"), and a
     * locked crate not downloaded ("but --offline was specified").
     */
    private static boolean isMissingCrate(String stderr) {
        return stderr.contains("offline mode")
                || stderr.contains("no matching package")
                || stderr.contains("--offline was specified");
    }

    /**
     * The first line of {@code stderr} that starts with {@code error}, else its first line that is
     * not blank, cut to {@link #MAX_ERROR_LINE} UTF-16 units by {@link FailureMessage#cut}, then
     * escaped, so no escape is cut; null when it is blank.
     */
    static String firstErrorLine(String stderr) {
        String first = null;
        for (String line : stderr.split("\r\n|\r|\n")) {
            String trimmed = line.strip();
            if (trimmed.startsWith("error")) {
                first = trimmed;
                break;
            }
            if (first == null && !trimmed.isEmpty()) {
                first = trimmed;
            }
        }
        if (first == null) {
            return null;
        }
        return FailureMessage.printable(FailureMessage.cut(first, MAX_ERROR_LINE));
    }
}
