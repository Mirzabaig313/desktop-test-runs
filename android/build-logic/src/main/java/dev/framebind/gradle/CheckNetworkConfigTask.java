package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;

/**
 * {@code checkNetworkConfig<Variant>}: checks the network security config ({@link
 * NetworkConfigRules}) and the data extraction rules ({@link DataExtractionRules}) that the variant
 * ships. The Android plugin offers the merged resources only in compiled form, so the task finds
 * the source files as the resource merger does.
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckNetworkConfigTask extends DefaultTask {
    /** Called by Gradle. */
    public CheckNetworkConfigTask() {}

    /** {@return the variant's final merged manifest} */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifest();

    /** {@return the app's manifest, which may have {@link NetworkConfigRules#USER_CA_IN_DEBUG}} */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getAppManifest();

    /** {@return the files that the app's manifest refers to, present or not} */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /** {@return whether the variant is debuggable} */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * {@return the absolute paths of the app module's resource folders, highest priority first}
     * Read when the task runs, so that a folder added late is seen.
     */
    @Input
    public abstract ListProperty<String> getResourceFolders();

    /**
     * {@return the same folders as files} With them a changed resource runs the check again, after
     * the task that generates it. Their order is in {@link #getResourceFolders}.
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getResourceFiles();

    /** {@return the resource folders of the variant's libraries} */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getLibraryResources();

    /** {@return a file written when the check passes} Gradle can then skip an unchanged run. */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Checks both files. */
    @TaskAction
    public void check() {
        // So that a failing run leaves no marker.
        TaskFiles.delete(getPassedMarker().get().getAsFile(), "passedMarker");
        boolean userCaInDebug =
                AppManifest.read(getAppManifest().get().getAsFile())
                        .getSecurityOffKeys()
                        .contains(NetworkConfigRules.USER_CA_IN_DEBUG);
        File mergedManifest = getMergedManifest().get().getAsFile();
        List<File> appFolders = getResourceFolders().get().stream().map(File::new).toList();
        Set<File> libraryFolders = getLibraryResources().getFiles();
        List<String> problems =
                new ArrayList<>(
                        NetworkConfigRules.variantProblems(
                                mergedManifest,
                                appFolders,
                                libraryFolders,
                                getDebuggable().get(),
                                userCaInDebug));
        problems.addAll(
                DataExtractionRules.variantProblems(mergedManifest, appFolders, libraryFolders));
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
        TaskFiles.write(getPassedMarker().get().getAsFile(), "passedMarker", "passed\n");
    }
}
