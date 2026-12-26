package dev.framebind.gradle;

import java.io.File;
import org.gradle.api.DefaultTask;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;

/**
 * Checks the app's manifest as a task of the module, run by hand: no task depends on it. The
 * plugin reads the manifest while the module configures, and each variant's own check
 * ({@link CheckAppVariantTask}) reads it again on every packaging path. This task is up to date
 * while the manifest and the files whose presence the checks read are unchanged.
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckAppManifestTask extends DefaultTask {
    /** Creates the task; Gradle instantiates it. */
    public CheckAppManifestTask() {}

    /**
     * The manifest to check. Absolute paths matter: the failure messages name the file.
     *
     * @return the manifest's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /**
     * The files whose presence the checks read ({@link AppManifest#getFilesChecked}), present or
     * not, so the task reruns when one appears or goes.
     *
     * @return the files
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /**
     * Written when the check passes, so Gradle can tell the task is up to date.
     *
     * @return the marker file
     */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /**
     * Reads the manifest; a failure names the file and the key, and leaves no marker from an
     * earlier pass.
     */
    @TaskAction
    public void check() {
        File marker = getPassedMarker().get().getAsFile();
        TaskFiles.delete(marker, "passedMarker");
        AppManifest.read(getManifest().get().getAsFile());
        TaskFiles.write(marker, "passedMarker", "passed\n");
    }
}
