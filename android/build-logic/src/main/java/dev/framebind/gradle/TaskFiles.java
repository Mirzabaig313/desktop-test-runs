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

/** Reads and writes the tasks' files. Each function takes the task setting that a failure names. */
final class TaskFiles {
    private TaskFiles() {}

    /** Writes {@code text} as UTF-8. */
    static void write(File file, String key, String text) {
        try {
            Files.writeString(file.toPath(), text, StandardCharsets.UTF_8);
        } catch (IOException e) {
            throw cannotWrite(file, key, e);
        }
    }

    /** Passes a checked artifact on unchanged. */
    static void copy(File from, File to, String key) {
        try {
            Files.copy(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING);
        } catch (IOException e) {
            throw cannotWrite(to, key, e);
        }
    }

    /** Deletes an output, so that a failing run leaves none from an earlier one. */
    static void delete(File file, String key) {
        try {
            Files.deleteIfExists(file.toPath());
        } catch (IOException e) {
            throw new GradleException(FailureMessage.of(file, key, "cannot be deleted"), e);
        }
    }

    /** Deletes a folder and everything in it. */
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

    /** Makes a folder and its parents. */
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
