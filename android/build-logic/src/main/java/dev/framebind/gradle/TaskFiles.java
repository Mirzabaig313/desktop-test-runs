package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Comparator;
import java.util.stream.Stream;
import org.gradle.api.GradleException;

/** Writes the checks' outputs; a failure keeps the plugin's form and names the task's setting. */
final class TaskFiles {
    private TaskFiles() {}

    /**
     * Writes {@code text} to {@code file} as UTF-8.
     *
     * @param file the output
     * @param key the task's setting that names the output, named in a failure
     * @param text what to write
     * @throws GradleException when the file cannot be written
     */
    static void write(File file, String key, String text) {
        try {
            Files.writeString(file.toPath(), text, StandardCharsets.UTF_8);
        } catch (IOException e) {
            throw cannotWrite(file, key, e);
        }
    }

    /**
     * Copies a transformed artifact through unchanged: the checks read the merged manifest and
     * pass it on, so the APK holds exactly what it held without them.
     *
     * @param from the artifact as the check received it
     * @param to the artifact the next consumer receives
     * @param key the task's setting that names the output, named in a failure
     * @throws GradleException when the file cannot be copied
     */
    static void copy(File from, File to, String key) {
        try {
            Files.copy(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING);
        } catch (IOException e) {
            throw cannotWrite(to, key, e);
        }
    }

    /**
     * Deletes an output when it exists, so a failing run leaves none from an earlier pass.
     *
     * @param file the output
     * @param key the task's setting that names the output, named in a failure
     * @throws GradleException when the file exists and cannot be deleted
     */
    static void delete(File file, String key) {
        try {
            Files.deleteIfExists(file.toPath());
        } catch (IOException e) {
            throw new GradleException(FailureMessage.of(file, key, "cannot be deleted"), e);
        }
    }

    /**
     * Deletes a folder and everything in it when it exists, deepest first.
     *
     * @param folder the folder
     * @param key the task's setting that names the folder, named in a failure
     * @throws GradleException when a file in it cannot be deleted
     */
    static void deleteFolder(File folder, String key) {
        if (!Files.exists(folder.toPath(), LinkOption.NOFOLLOW_LINKS)) {
            return;
        }
        try (Stream<Path> paths = Files.walk(folder.toPath())) {
            for (Path path : paths.sorted(Comparator.reverseOrder()).toList()) {
                Files.delete(path);
            }
        } catch (IOException | UncheckedIOException e) {
            throw new GradleException(FailureMessage.of(folder, key, "cannot be deleted"), e);
        }
    }

    /**
     * Makes an output folder and its parents; one that exists already is kept.
     *
     * @param folder the output folder
     * @param key the task's setting that names the folder, named in a failure
     * @throws GradleException when the folder cannot be made
     */
    static void makeFolder(File folder, String key) {
        try {
            Files.createDirectories(folder.toPath());
        } catch (IOException e) {
            throw new GradleException(FailureMessage.of(folder, key, "cannot be made"), e);
        }
    }

    private static GradleException cannotWrite(File file, String key, IOException cause) {
        return new GradleException(FailureMessage.of(file, key, "cannot be written"), cause);
    }
}
