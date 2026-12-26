package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;

/**
 * {@code checkFinalManifest<Variant>}: the merged-manifest rules and the permission check, run
 * on the variant's final merged manifest, after every transform, the ones the app's build file or
 * a later plugin adds included. The plugin makes the AGP tasks that consume that manifest depend
 * on it ({@link ManifestChecks#registerFinalManifestCheck}).
 *
 * <p>As {@code checkTestApkManifest<Variant>} it reads the {@code AndroidTest} APK's final merged
 * manifest instead, with that APK's rules ({@link MergedManifestRules#testApkProblems}) and the
 * same permission check ({@link ManifestChecks#registerTestApkManifestCheck}).
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckFinalManifestTask extends DefaultTask implements AppLauncherInputs {
    /** Creates the task; Gradle instantiates it. */
    public CheckFinalManifestTask() {}

    /**
     * The variant's final merged manifest. Absolute paths matter: the failures name it.
     *
     * @return the file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifest();

    /**
     * The app's manifest, whose {@code permission.*} keys are the list. Absolute paths matter: the
     * failure names it.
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
     * Whether the manifest is the {@code AndroidTest} APK's, checked with that APK's rules.
     *
     * @return the setting
     */
    @Input
    public abstract Property<Boolean> getTestApk();

    /**
     * The folder of AGP's manifest merger reports, named in a failure's hint. Only its path is
     * used.
     *
     * @return the folder
     */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /**
     * Written when the check passes, so Gradle can tell the task is up to date.
     *
     * @return the marker file
     */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Runs both checks on the final manifest; every failure is one line. */
    @TaskAction
    public void check() {
        // A marker on disk is from a passing run of these inputs, never an older one.
        TaskFiles.delete(getPassedMarker().get().getAsFile(), "passedMarker");
        File merged = getMergedManifest().get().getAsFile();
        File appManifest = getAppManifest().get().getAsFile();
        File reports = getMergeReports().get().getAsFile();
        List<String> problems =
                new ArrayList<>(
                        getTestApk().get()
                                ? MergedManifestRules.testApkProblems(merged, reports)
                                : MergedManifestRules.problems(
                                        merged,
                                        getDebuggable().get(),
                                        reports,
                                        appLaunchers(),
                                        appManifests()));
        problems.addAll(
                CheckPermissionsTask.unlistedPermissions(
                        appManifest,
                        SafeXml.requestedPermissions(merged),
                        AppManifest.read(appManifest).getPermissions(),
                        reports));
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
        TaskFiles.write(getPassedMarker().get().getAsFile(), "passedMarker", "passed\n");
    }
}
