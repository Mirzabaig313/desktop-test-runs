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
 * {@code checkAppManifest}: checks the app's manifest. For running by hand, since every build
 * checks the manifest anyway.
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckAppManifestTask extends DefaultTask {
    /** Called by Gradle. */
    public CheckAppManifestTask() {}

    /**
     * {@return the app's manifest} Failures name its path, so the absolute path is part of the
     * input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /** {@return the files that the app's manifest refers to, present or not} */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /** {@return a file written when the check passes} Gradle can then skip an unchanged run. */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Reads the manifest, which checks it. */
    @TaskAction
    public void check() {
        File marker = getPassedMarker().get().getAsFile();
        TaskFiles.delete(marker, "passedMarker");
        AppManifest.read(getManifest().get().getAsFile());
        TaskFiles.write(marker, "passedMarker", "passed\n");
    }
}
