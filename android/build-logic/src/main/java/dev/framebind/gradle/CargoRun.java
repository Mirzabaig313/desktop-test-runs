package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.List;
import org.gradle.api.GradleException;

/**
 * Runs {@code cargo metadata}, which never changes {@code Cargo.lock} and never downloads. It uses
 * a {@code ProcessBuilder}, since Gradle's {@code ExecOperations} cannot limit the time.
 */
final class CargoRun {
    /** Long enough to wait for Cargo's lock while another build runs. */
    static final Duration TIMEOUT = Duration.ofMinutes(30);

    /** The output is read into memory. A large workspace prints less than 1 MB. */
    static final long MAX_OUTPUT_BYTES = 16L * 1024 * 1024;

    static final BoundedProcess.Limits LIMITS =
            new BoundedProcess.Limits(TIMEOUT, MAX_OUTPUT_BYTES, BoundedProcess.MAX_ERROR_BYTES);

    /** The longest part of cargo's error line that a failure repeats. */
    static final int MAX_ERROR_LINE = 300;

    private static final String LOCK_WAIT = "Blocking waiting for file lock";

    private static final String KEPT_NAME = "cargo-metadata";

    private CargoRun() {}

    /**
     * What {@code cargo metadata} prints in {@code workspace}.
     *
     * @param manifest the app's manifest, named in a failure
     * @param cargo the absolute path of {@code cargo}
     * @param workspace the Cargo workspace's folder
     * @param limits the time and the sizes that the run may take
     * @param failures where a failed run's output is kept
     * @throws GradleException when the run fails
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
            throw failure(manifest, "cargo metadata's output cannot be read", e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw failure(manifest, "cargo metadata was interrupted", e);
        }
        return output(manifest, result, limits, failures);
    }

    private static String output(
            File manifest,
            BoundedProcess.Result result,
            BoundedProcess.Limits limits,
            FailureOutput failures) {
        // Also when it was cut, since a failure needs only its start.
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
     * The failure for a run that exited with an error. For a stale lock file and for a crate that
     * is not downloaded, the message says what to run. For any other error the output is kept in a
     * file, and cargo's first error line is the cause, which {@code --stacktrace} shows.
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

    /** Cargo's wording differs between versions, but always ends like this. */
    private static boolean isStaleLock(String stderr) {
        return stderr.contains("--locked was passed");
    }

    /**
     * Cargo's wording for a crate that the index lacks, a git source that is not checked out, and a
     * locked crate that is not downloaded. Checked with cargo 1.99 to 1.101.
     */
    private static boolean isMissingCrate(String stderr) {
        return stderr.contains("offline mode")
                || stderr.contains("no matching package")
                || stderr.contains("--offline was specified");
    }

    /**
     * The first line that starts with {@code error}, else the first that is not blank, else null.
     * Cut before it is escaped, so that no escape is cut.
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
