package dev.framebind.gradle;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.SeekableByteChannel;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.nio.file.attribute.FileAttribute;
import java.nio.file.attribute.PosixFilePermissions;
import java.util.EnumSet;
import org.gradle.api.GradleException;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.ProjectLayout;
import org.gradle.api.tasks.Internal;

/**
 * Where a task keeps the output of a tool that failed, for the developer: a failure message quotes
 * nothing of a tool's output (rule 76), so it names this file instead. A file is written when
 * {@code cargo metadata}, {@code llvm-nm} or {@code llvm-readelf} exits with an error, and only
 * then; it holds what the run read, so it is bounded as the run is ({@link BoundedProcess.Limits}).
 *
 * <p>Each task has its own folder under the module's {@code build/framebind/failures/}. The task
 * empties it when it starts ({@link Keeper#clearFailureOutput}), so after a run it holds only
 * what that run kept; a task that does not run ({@code -x}, {@code onlyIf}) leaves the last run's
 * files in place.
 *
 * <p>A kept file can hold local paths (with the user's name), lines of the workspace's
 * configuration and text from the environment that the tool quotes; it is not for sharing. Where
 * the file system has POSIX permissions, the folder is the owner's only ({@code rwx------}) and
 * the file too ({@code rw-------}); elsewhere they keep the file system's default.
 *
 * @param folder the task's folder
 * @param projectFolder the module's folder; a message names the file relative to it
 */
record FailureOutput(File folder, File projectFolder) {
    /** The task setting named when the folder cannot be emptied ({@link #clear}). */
    static final String KEY = "failureOutputs";

    /**
     * A task that runs a tool and keeps the tool's output when it fails.
     */
    interface Keeper {
        /**
         * The task's folder of kept outputs, {@code build/framebind/failures/<task>}. Only its path
         * is used.
         *
         * @return the folder
         */
        @Internal
        DirectoryProperty getFailureOutputs();

        /**
         * The module's folder; a message names a kept file relative to it. Only its path is used.
         *
         * @return the folder
         */
        @Internal
        DirectoryProperty getProjectFolder();

        /**
         * Deletes what earlier runs kept in the task's folder; a task calls it when it starts.
         *
         * @return where this run keeps a failed tool's output
         */
        default FailureOutput clearFailureOutput() {
            FailureOutput output =
                    new FailureOutput(
                            getFailureOutputs().get().getAsFile(),
                            getProjectFolder().get().getAsFile());
            output.clear();
            return output;
        }
    }

    /**
     * Points {@code task}'s folders at {@code build/framebind/failures/<task>} and the module.
     *
     * @param task the task
     * @param name the task's name
     * @param layout the module's layout
     */
    static void configure(Keeper task, String name, ProjectLayout layout) {
        task.getFailureOutputs().set(layout.getBuildDirectory().dir("framebind/failures/" + name));
        task.getProjectFolder().set(layout.getProjectDirectory());
    }

    /**
     * The first error line of a failed tool, as the cause of its failure: shown with
     * {@code --stacktrace}, not in the failure's message (rule 76). It carries no stack of its own.
     */
    static final class ErrorLine extends Exception {
        private static final long serialVersionUID = 1L;

        /**
         * Wraps the line.
         *
         * @param line the line, escaped and cut ({@link CargoRun#firstErrorLine})
         */
        ErrorLine(String line) {
            super(line, null, false, false);
        }

        /**
         * The cause for a failure: the first error line of {@code errorStart}, or null when the
         * tool printed no error line.
         *
         * @param errorStart the start of the tool's error output
         * @return the cause, or null
         */
        static ErrorLine of(String errorStart) {
            String first = CargoRun.firstErrorLine(errorStart);
            return first == null ? null : new ErrorLine(first);
        }
    }

    /**
     * Deletes the folder and what it holds, so no file from an earlier run remains.
     *
     * @throws org.gradle.api.GradleException when a file in it cannot be deleted
     */
    void clear() {
        TaskFiles.deleteFolder(folder, KEY);
    }

    /** What a failure message adds when the tool printed an error line. */
    static final String FIRST_LINE_HINT = " (--stacktrace shows its first error line)";

    /**
     * The failure for a tool that exited with an error: {@code what}, then where its output is
     * kept, and the stack-trace hint when it printed an error line. That line, cut and escaped,
     * is the cause; a failure to write the file is added as suppressed, so {@code --stacktrace}
     * shows it too.
     *
     * @param file the file the failure names
     * @param key the key the failure names
     * @param name the kept file's name without {@code .txt}, the tool's
     * @param what what went wrong, without any of the tool's output
     * @param result the run
     * @return the failure, to throw
     */
    GradleException failed(
            File file, String key, String name, String what, BoundedProcess.Result result) {
        ErrorLine cause = ErrorLine.of(new String(result.errorStart(), StandardCharsets.UTF_8));
        Kept kept = keep(name, result);
        GradleException failure =
                new GradleException(
                        FailureMessage.of(
                                file,
                                key,
                                what
                                        + "; "
                                        + kept.hint()
                                        + (cause == null ? "" : FIRST_LINE_HINT)),
                        cause);
        if (kept.writeFailure() != null) {
            failure.addSuppressed(kept.writeFailure());
        }
        return failure;
    }

    /**
     * The result of keeping a run's output.
     *
     * @param hint what a failure message says: where the output is, or that it could not be
     *     written there
     * @param writeFailure why it could not be written, or null
     */
    record Kept(String hint, IOException writeFailure) {}

    /**
     * Writes the error output and the output of a failed run to {@code <folder>/<name>.txt},
     * owner-only where the file system has POSIX permissions.
     *
     * @param name the file's name without {@code .txt}, the tool's ({@code llvm-nm},
     *     {@code cargo-metadata})
     * @param result the run
     * @return the hint and any write failure
     */
    Kept keep(String name, BoundedProcess.Result result) {
        File file = new File(folder, name + ".txt");
        String shown = FailureMessage.printable(relative(file));
        ByteArrayOutputStream text = new ByteArrayOutputStream();
        text.writeBytes("error output:\n".getBytes(StandardCharsets.UTF_8));
        text.writeBytes(result.errorStart());
        if (result.errorCut()) {
            text.writeBytes("\n(cut)".getBytes(StandardCharsets.UTF_8));
        }
        text.writeBytes("\noutput:\n".getBytes(StandardCharsets.UTF_8));
        text.writeBytes(result.output());
        try {
            writeOwnerOnly(file.toPath(), text.toByteArray());
        } catch (IOException e) {
            return new Kept("its output could not be written to " + shown, e);
        }
        return new Kept("its output is in " + shown, null);
    }

    /**
     * Makes the folder and writes {@code file}, both readable by the owner only when the file
     * system has POSIX permissions: the text may hold paths and configuration lines.
     */
    private void writeOwnerOnly(Path file, byte[] bytes) throws IOException {
        Path dir = folder.toPath();
        boolean posix = dir.getFileSystem().supportedFileAttributeViews().contains("posix");
        Files.createDirectories(dir);
        FileAttribute<?>[] ownerOnly = {};
        if (posix) {
            // Set, not only asked for at creation: a folder that exists keeps its old permissions.
            Files.setPosixFilePermissions(dir, PosixFilePermissions.fromString("rwx------"));
            ownerOnly =
                    new FileAttribute<?>[] {
                        PosixFilePermissions.asFileAttribute(
                                PosixFilePermissions.fromString("rw-------"))
                    };
        }
        // A file from an earlier run, or a link left at the path, goes first: CREATE_NEW makes
        // the file here, with the permissions above, and refuses anything still in the way.
        Files.deleteIfExists(file);
        try (SeekableByteChannel channel =
                Files.newByteChannel(
                        file,
                        EnumSet.of(StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE),
                        ownerOnly)) {
            ByteBuffer buffer = ByteBuffer.wrap(bytes);
            while (buffer.hasRemaining()) {
                channel.write(buffer);
            }
        }
    }

    private String relative(File file) {
        Path path = file.toPath().toAbsolutePath().normalize();
        Path project = projectFolder.toPath().toAbsolutePath().normalize();
        return path.startsWith(project) ? project.relativize(path).toString() : path.toString();
    }
}
