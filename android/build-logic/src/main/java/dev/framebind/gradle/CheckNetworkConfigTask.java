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
 * {@code checkNetworkConfig<Variant>}: fails when the network security config the variant ships
 * breaks one of the {@link NetworkConfigRules}, or the file of its data extraction rules one of the
 * {@link DataExtractionRules}. It reads each name from the variant's final merged
 * manifest and finds the file among the variant's resources as the resource merger does: the app
 * module's resource folders, static and generated, highest priority first (a debug overlay before
 * {@code src/main/res}), then its libraries' resources. AGP 9.5.1 keeps the merged resources only
 * as compiled aapt2 files and offers no public artifact of them, so the check reads the sources
 * the merge takes. The plugin makes the tasks that consume the final merged manifest and the
 * packaging tasks depend on it ({@link ManifestChecks#registerNetworkConfigCheck}).
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckNetworkConfigTask extends DefaultTask {
    /** Creates the task; Gradle instantiates it. */
    public CheckNetworkConfigTask() {}

    /**
     * The variant's final merged manifest. Absolute paths matter: a failure may name it.
     *
     * @return the file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifest();

    /**
     * The app's manifest, which may carry {@link NetworkConfigRules#USER_CA_IN_DEBUG}.
     *
     * @return the app's manifest
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getAppManifest();

    /**
     * The files whose presence reading the app's manifest checks
     * ({@link AppManifest#getFilesChecked}).
     *
     * @return the files, present or not
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /**
     * Whether the variant is debuggable ({@code Component.getDebuggable()}).
     *
     * @return the setting
     */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * The absolute paths of the app module's final resource folders, static and generated,
     * highest priority first, read when the task runs: a folder that a build file's
     * {@code onVariants} callback adds after the plugin's is there by then.
     *
     * @return the paths
     */
    @Input
    public abstract ListProperty<String> getResourceFolders();

    /**
     * The same folders as files, so a change to a resource reruns the check and the task that
     * generates a folder runs first. Their order is in {@link #getResourceFolders}.
     *
     * @return the folders
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getResourceFiles();

    /**
     * The resource folders of the variant's libraries, from its runtime classpath. Absolute paths
     * matter: a failure may name a file in one.
     *
     * @return the folders
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getLibraryResources();

    /**
     * Written when the check passes, so Gradle can tell the task is up to date.
     *
     * @return the marker file
     */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Finds the two files the variant ships and checks them; every failure is one line. */
    @TaskAction
    public void check() {
        // A marker on disk is from a passing run of these inputs, never an older one.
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
