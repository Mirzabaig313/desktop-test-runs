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
 * {@code checkMergedManifest<Variant>}: fails when the merged manifest breaks one of the {@link
 * MergedManifestRules}. It passes the merged manifest on unchanged, so every task that uses it runs
 * this check first.
 */
@DisableCachingByDefault(
        because = "It copies one small file; rerunning the check is cheaper than a cache entry")
public abstract class CheckMergedManifestTask extends DefaultTask implements AppLauncherInputs {
    /** Called by Gradle. */
    public CheckMergedManifestTask() {}

    /**
     * {@return the merged manifest} Failures name its path, so the absolute path is part of the
     * input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getMergedManifestIn();

    /** {@return whether the variant is debuggable} */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /** {@return the folder of the merger's reports} Failures name it. */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /** {@return the merged manifest, passed on unchanged} */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /** Checks the rules and passes the merged manifest on. */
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
