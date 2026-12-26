package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.junit.Assume.assumeTrue;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.attribute.PosixFilePermissions;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** A failed tool's output kept in a file, and the hint a failure message names it with. */
public class FailureOutputTest {
    /** The module's folder of each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    @Test
    public void theErrorOutputAndTheOutputAreKeptAndNamedRelativeToTheModule() throws IOException {
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        String hint = kept.keep("llvm-nm", result("bad\n", false, "out")).hint();
        assertEquals("its output is in build/framebind/failures/check/llvm-nm.txt", hint);
        assertEquals(
                "error output:\nbad\n\noutput:\nout",
                Files.readString(new File(failures(), "llvm-nm.txt").toPath()));
    }

    @Test
    public void aCutErrorOutputSaysSo() throws IOException {
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        kept.keep("cargo-metadata", result("start", true, ""));
        assertEquals(
                "error output:\nstart\n(cut)\noutput:\n",
                Files.readString(new File(failures(), "cargo-metadata.txt").toPath()));
    }

    @Test
    public void aFolderOutsideTheModuleIsNamedWhole() {
        File outside = new File(folder.getRoot(), "elsewhere");
        FailureOutput kept = new FailureOutput(outside, new File(folder.getRoot(), "module"));
        assertEquals(
                "its output is in " + new File(outside, "llvm-nm.txt").getPath(),
                kept.keep("llvm-nm", result("", false, "")).hint());
    }

    @Test
    public void aFileThatCannotBeWrittenIsNamedSo() throws IOException {
        // A regular file where the folder belongs: nothing can be written below it.
        File blocker = folder.newFile("blocker");
        FailureOutput kept = new FailureOutput(blocker, folder.getRoot());
        assertEquals(
                "its output could not be written to blocker/llvm-nm.txt",
                kept.keep("llvm-nm", result("", false, "")).hint());
    }

    @Test
    public void aFailedWriteKeepsItsErrorForTheStackTrace() throws IOException {
        File blocker = folder.newFile("blocker");
        FailureOutput kept = new FailureOutput(blocker, folder.getRoot());
        GradleException failure =
                kept.failed(
                        new File("/a/app/framebind-app.properties"),
                        "app.rust.crate",
                        "llvm-nm",
                        "llvm-nm could not read x",
                        result("error: bad\n", false, ""));
        assertEquals(
                "framebind-app: /a/app/framebind-app.properties: app.rust.crate: llvm-nm could not"
                        + " read x; its output could not be written to blocker/llvm-nm.txt"
                        + " (--stacktrace shows its first error line)",
                failure.getMessage());
        assertEquals("error: bad", failure.getCause().getMessage());
        assertEquals(1, failure.getSuppressed().length);
        assertTrue(failure.getSuppressed()[0] instanceof IOException);
    }

    @Test
    public void aToolWithoutAnErrorLineGetsNoCauseAndNoStackTraceHint() {
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        GradleException failure =
                kept.failed(
                        new File("/a/app/framebind-app.properties"),
                        "app.rust.crate",
                        "llvm-nm",
                        "llvm-nm could not read x",
                        result("", false, ""));
        assertEquals(
                "framebind-app: /a/app/framebind-app.properties: app.rust.crate: llvm-nm could not"
                        + " read x; its output is in build/framebind/failures/check/llvm-nm.txt",
                failure.getMessage());
        assertNull(failure.getCause());
        assertEquals(0, failure.getSuppressed().length);
    }

    @Test
    public void theFolderAndTheFileAreTheOwnersOnlyOnPosix() throws IOException {
        assumeTrue(
                FileSystems.getDefault().supportedFileAttributeViews().contains("posix"));
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        kept.keep("llvm-nm", result("bad", false, ""));
        assertEquals(
                PosixFilePermissions.fromString("rwx------"),
                Files.getPosixFilePermissions(failures().toPath()));
        assertEquals(
                PosixFilePermissions.fromString("rw-------"),
                Files.getPosixFilePermissions(new File(failures(), "llvm-nm.txt").toPath()));
    }

    @Test
    public void aFolderAndAFileLeftOpenToOthersAreMadeTheOwnersOnly() throws IOException {
        assumeTrue(
                FileSystems.getDefault().supportedFileAttributeViews().contains("posix"));
        // Left by a run without clear(): a folder and a file that others may read.
        File file = new File(failures(), "llvm-nm.txt");
        Files.createDirectories(failures().toPath());
        Files.setPosixFilePermissions(
                failures().toPath(), PosixFilePermissions.fromString("rwxr-xr-x"));
        Files.writeString(file.toPath(), "from an earlier run");
        Files.setPosixFilePermissions(file.toPath(), PosixFilePermissions.fromString("rw-r--r--"));
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        kept.keep("llvm-nm", result("bad", false, ""));
        assertEquals(
                PosixFilePermissions.fromString("rwx------"),
                Files.getPosixFilePermissions(failures().toPath()));
        assertEquals(
                PosixFilePermissions.fromString("rw-------"),
                Files.getPosixFilePermissions(file.toPath()));
        assertEquals("error output:\nbad\noutput:\n", Files.readString(file.toPath()));
    }

    @Test
    public void clearRemovesWhatAnEarlierRunKept() throws IOException {
        FailureOutput kept = new FailureOutput(failures(), folder.getRoot());
        kept.keep("llvm-nm", result("bad", false, ""));
        kept.clear();
        assertFalse(failures().exists());
    }

    @Test
    public void aKeptPathIsEscaped() {
        FailureOutput kept =
                new FailureOutput(new File(folder.getRoot(), "a‮b"), folder.getRoot());
        assertEquals(
                "its output is in a\\u202eb/llvm-nm.txt",
                kept.keep("llvm-nm", result("", false, "")).hint());
    }

    private File failures() {
        return new File(folder.getRoot(), "build/framebind/failures/check");
    }

    private static BoundedProcess.Result result(String error, boolean cut, String output) {
        return new BoundedProcess.Result(
                BoundedProcess.Ending.EXITED,
                1,
                output.getBytes(StandardCharsets.UTF_8),
                error.getBytes(StandardCharsets.UTF_8),
                cut);
    }
}
