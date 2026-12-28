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
 * {@code checkFinalManifest<Variant>}: checks the rules and the permissions on the final merged
 * manifest, after changes that the app's build file or another plugin makes to it. {@code
 * checkTestApkManifest<Variant>} does the same for the AndroidTest APK, with that APK's rules.
 */
@DisableCachingByDefault(
        because = "Its output is a marker; rerunning the check is cheaper than a cache entry")
public abstract class CheckFinalManifestTask extends DefaultTask implements AppLauncherInputs {
    /** Called by Gradle. */
    public CheckFinalManifestTask() {}

    /**
     * {@return the final merged manifest} Failures name its path, so the absolute path is part of
     * the input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifest();

    /** {@return the app's manifest, which lists the permissions} */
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

    /** {@return whether the manifest belongs to the AndroidTest APK} */
    @Input
    public abstract Property<Boolean> getTestApk();

    /** {@return the folder of the merger's reports} Failures name it. */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /** {@return a file written when the check passes} Gradle can then skip an unchanged run. */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Runs both checks. */
    @TaskAction
    public void check() {
        // So that a failing run leaves no marker.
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
