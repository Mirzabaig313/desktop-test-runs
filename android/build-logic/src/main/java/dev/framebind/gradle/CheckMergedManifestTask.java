package dev.framebind.gradle;

import org.gradle.api.DefaultTask;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;

/**
 * {@code checkMergedManifest<Variant>}: fails when a variant's merged manifest breaks one of the
 * {@link MergedManifestRules}. It transforms the merged manifest, passing it on unchanged, so
 * every task that uses it (each APK, bundle, universal APK, install and the APKs extracted from a
 * bundle) runs the check first. A transform the app's own build file or a later plugin adds after
 * this one is seen by {@link CheckFinalManifestTask}. The {@code AndroidTest} APK has its own
 * manifest, checked by {@code checkTestApkManifest<Variant>}.
 */
@DisableCachingByDefault(
        because = "It copies one small file; rerunning the check is cheaper than a cache entry")
public abstract class CheckMergedManifestTask extends DefaultTask implements AppLauncherInputs {
    /** Creates the task; Gradle instantiates it. */
    public CheckMergedManifestTask() {}

    /**
     * The merged manifest as the check receives it. Absolute paths matter: the failures name it.
     *
     * @return the file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifestIn();

    /**
     * Whether the variant is debuggable ({@code Component.getDebuggable()}).
     *
     * @return the setting
     */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * The folder of AGP's manifest merger reports, named in a failure's hint. Only its path is
     * used.
     *
     * @return the folder
     */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /**
     * The merged manifest passed on, unchanged.
     *
     * @return the file
     */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /** Checks the rules, then passes the merged manifest on. */
    @TaskAction
    public void check() {
        MergedManifestRules.check(
                getMergedManifestIn().get().getAsFile(),
                getDebuggable().get(),
                getMergeReports().get().getAsFile(),
                appLaunchers(),
                appManifests());
        TaskFiles.copy(
                getMergedManifestIn().get().getAsFile(),
                getMergedManifestOut().get().getAsFile(),
                "mergedManifestOut");
    }
}
