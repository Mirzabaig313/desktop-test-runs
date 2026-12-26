package dev.framebind.gradle;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;
import static org.junit.Assume.assumeFalse;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** A task's output written, and a failed write reported in the plugin's form. */
public class TaskFilesTest {
    /** Where each case writes. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    @Test
    public void writesTheText() throws IOException {
        File file = new File(folder.getRoot(), "report.txt");
        TaskFiles.write(file, "report", "a\n");
        assertEquals("a\n", Files.readString(file.toPath()));
    }

    @Test
    public void copyHandsOnTheSameBytes() throws IOException {
        File from = new File(folder.getRoot(), "in.xml");
        byte[] bytes = {'<', 'm', '/', '>', 0, (byte) 0xFF, '\r', '\n'};
        Files.write(from.toPath(), bytes);
        File to = new File(folder.getRoot(), "out.xml");
        Files.writeString(to.toPath(), "an older, longer output that the copy replaces");
        TaskFiles.copy(from, to, "mergedManifestOut");
        assertArrayEquals(bytes, Files.readAllBytes(to.toPath()));
    }

    @Test
    public void aFailedCopyNamesTheFileAndTheSetting() throws IOException {
        File from = folder.newFile("in.xml");
        File to = new File(folder.newFile("blocker"), "out.xml");
        GradleException failure =
                assertThrows(
                        GradleException.class, () -> TaskFiles.copy(from, to, "mergedManifestOut"));
        assertEquals(
                "framebind-app: " + to.getPath() + ": mergedManifestOut: cannot be written",
                failure.getMessage());
    }

    @Test
    public void deleteRemovesAStaleOutput() throws IOException {
        File stale = folder.newFile("report.txt");
        TaskFiles.delete(stale, "report");
        assertFalse(stale.exists());
        TaskFiles.delete(stale, "report");
    }

    @Test
    public void aFailedDeleteNamesTheFileAndTheSetting() throws IOException {
        // A folder that is not empty cannot be deleted as a file.
        File folderOutput = folder.newFolder("report.txt");
        Files.writeString(new File(folderOutput, "inside").toPath(), "x");
        GradleException failure =
                assertThrows(GradleException.class, () -> TaskFiles.delete(folderOutput, "report"));
        assertEquals(
                "framebind-app: " + folderOutput.getPath() + ": report: cannot be deleted",
                failure.getMessage());
    }

    @Test
    public void makeFolderMakesTheFolderAndItsParents() {
        File made = new File(folder.getRoot(), "a/b");
        TaskFiles.makeFolder(made, "outputDir");
        assertTrue(made.isDirectory());
        TaskFiles.makeFolder(made, "outputDir");
    }

    @Test
    public void aFolderThatCannotBeMadeNamesTheFolderAndTheSetting() throws IOException {
        File made = new File(folder.newFile("blocker"), "debug");
        GradleException failure =
                assertThrows(
                        GradleException.class, () -> TaskFiles.makeFolder(made, "outputDir"));
        assertEquals(
                "framebind-app: " + made.getPath() + ": outputDir: cannot be made",
                failure.getMessage());
    }

    @Test
    public void deleteFolderRemovesTheFolderAndWhatItHolds() throws IOException {
        File output = folder.newFolder("failures");
        Files.createDirectories(new File(output, "a/b").toPath());
        Files.writeString(new File(output, "a/b/c.txt").toPath(), "x");
        Files.writeString(new File(output, "d.txt").toPath(), "x");
        TaskFiles.deleteFolder(output, "failureOutputs");
        assertFalse(output.exists());
        TaskFiles.deleteFolder(output, "failureOutputs");
    }

    @Test
    public void aFolderThatCannotBeDeletedNamesTheFolderAndTheSetting() throws IOException {
        File output = folder.newFolder("failures");
        File locked = new File(output, "locked");
        assertTrue(locked.mkdir());
        Files.writeString(new File(locked, "kept.txt").toPath(), "x");
        assertTrue(locked.setWritable(false));
        try {
            // A user who may write to every folder (root) cannot run this case.
            assumeFalse(Files.isWritable(locked.toPath()));
            GradleException failure =
                    assertThrows(
                            GradleException.class,
                            () -> TaskFiles.deleteFolder(output, "failureOutputs"));
            assertEquals(
                    "framebind-app: " + output.getPath() + ": failureOutputs: cannot be deleted",
                    failure.getMessage());
        } finally {
            assertTrue(locked.setWritable(true));
        }
    }

    @Test
    public void aFailedWriteNamesTheFileAndTheSetting() throws IOException {
        // A regular file where the output's folder belongs: nothing can be written below it.
        File blocker = folder.newFile("blocker");
        File file = new File(blocker, "report.txt");
        GradleException failure =
                assertThrows(GradleException.class, () -> TaskFiles.write(file, "report", "a\n"));
        assertEquals(
                "framebind-app: " + file.getPath() + ": report: cannot be written",
                failure.getMessage());
    }
}
