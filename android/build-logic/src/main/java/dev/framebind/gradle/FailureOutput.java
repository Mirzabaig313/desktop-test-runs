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
 * Keeps the output of a tool that failed in a file. The failure's message names the file and never
 * quotes the output, which can hold local paths and text from the environment.
 *
 * <p>Each task has a folder below {@code build/framebind/failures/} and empties it when it starts.
 * Where the file system has POSIX permissions, only the owner can read the files.
 *
 * @param folder the task's folder
 * @param projectFolder the module's folder, which the paths in messages are relative to
 */
record FailureOutput(File folder, File projectFolder) {
    /** The setting that a failure to empty the folder names. */
    static final String KEY = "failureOutputs";

    /** A task that runs a tool and keeps its output when it fails. */
    interface Keeper {
        /** {@return the task's folder for kept output} */
        @Internal
        DirectoryProperty getFailureOutputs();

        /** {@return the module's folder} */
        @Internal
        DirectoryProperty getProjectFolder();

        /**
         * Deletes what earlier runs kept. Call it when the task starts.
         *
         * @return where this run keeps the output of a failed tool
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

    /** Sets the two folders of {@code task}. */
    static void configure(Keeper task, String name, ProjectLayout layout) {
        task.getFailureOutputs().set(layout.getBuildDirectory().dir("framebind/failures/" + name));
        task.getProjectFolder().set(layout.getProjectDirectory());
    }

    /** A tool's first error line, as the cause of the failure. {@code --stacktrace} shows it. */
    static final class ErrorLine extends Exception {
        private static final long serialVersionUID = 1L;

        ErrorLine(String line) {
            super(line, null, false, false);
        }

        /**
         * The cause from the start of a tool's error output, or null when there is no error line.
         */
        static ErrorLine of(String errorStart) {
            String first = CargoRun.firstErrorLine(errorStart);
            return first == null ? null : new ErrorLine(first);
        }
    }

    void clear() {
        TaskFiles.deleteFolder(folder, KEY);
    }

    static final String FIRST_LINE_HINT = " (--stacktrace shows its first error line)";

    /**
     * The failure of a tool that exited with an error. Its output is kept, and when that fails too,
     * the reason is added as suppressed.
     *
     * @param file the file that the failure names
     * @param key the key that the failure names
     * @param name the kept file's name without {@code .txt}
     * @param what what went wrong, without any of the tool's output
     * @param result the run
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
     * The result of {@link #keep}.
     *
     * @param hint what the failure says about the output
     * @param writeFailure why the output could not be written, or null
     */
    record Kept(String hint, IOException writeFailure) {}

    /** Writes the output of a run to {@code <folder>/<name>.txt}. */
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

    private void writeOwnerOnly(Path file, byte[] bytes) throws IOException {
        Path dir = folder.toPath();
        boolean posix = dir.getFileSystem().supportedFileAttributeViews().contains("posix");
        Files.createDirectories(dir);
        FileAttribute<?>[] ownerOnly = {};
        if (posix) {
            // A folder that exists keeps its old permissions, so they are set here.
            Files.setPosixFilePermissions(dir, PosixFilePermissions.fromString("rwx------"));
            ownerOnly =
                    new FileAttribute<?>[] {
                        PosixFilePermissions.asFileAttribute(
                                PosixFilePermissions.fromString("rw-------"))
                    };
        }
        // CREATE_NEW refuses a file or a link that is still there.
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
