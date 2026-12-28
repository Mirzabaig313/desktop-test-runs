package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.SortedSet;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;

/**
 * {@code checkPermissions<Variant>}: fails when the merged manifest requests a permission that the
 * app's manifest does not list, so that no library adds one unnoticed. It passes the merged
 * manifest on unchanged, so every task that uses it runs this check first.
 */
@DisableCachingByDefault(
        because = "Its output is a short report; rerunning the check is cheaper than a cache entry")
public abstract class CheckPermissionsTask extends DefaultTask {
    /** Called by Gradle. */
    public CheckPermissionsTask() {}

    /** {@return the merged manifest} */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getMergedManifest();

    /**
     * {@return the app's manifest} Failures name its path, so the absolute path is part of the
     * input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getAppManifest();

    /** {@return the files that the app's manifest refers to, present or not} */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /** {@return the folder of the merger's reports} Failures name it. */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /** {@return the merged manifest, passed on unchanged} */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /** {@return the requested permissions, one on each line, written when the check passes} */
    @OutputFile
    public abstract RegularFileProperty getReport();

    /** Compares the requested permissions with the listed ones. */
    @TaskAction
    public void check() {
        // So that a failing run leaves no report.
        TaskFiles.delete(getReport().get().getAsFile(), "report");
        File appManifest = getAppManifest().get().getAsFile();
        SortedSet<String> requested =
                SafeXml.requestedPermissions(getMergedManifest().get().getAsFile());
        List<String> unlisted =
                unlistedPermissions(
                        appManifest,
                        requested,
                        AppManifest.read(appManifest).getPermissions(),
                        getMergeReports().get().getAsFile());
        if (!unlisted.isEmpty()) {
            throw new GradleException(String.join("\n", unlisted));
        }
        StringBuilder report = new StringBuilder();
        requested.forEach(name -> report.append(name).append('\n'));
        TaskFiles.write(getReport().get().getAsFile(), "report", report.toString());
        TaskFiles.copy(
                getMergedManifest().get().getAsFile(),
                getMergedManifestOut().get().getAsFile(),
                "mergedManifestOut");
    }

    /**
     * One message for each requested permission that is not listed.
     *
     * @param appManifest the app's manifest, named in each message
     * @param requested the permissions that the merged manifest requests
     * @param listed the permissions that the app's manifest lists
     * @param mergeReports the folder of the merger's reports, named in a hint
     */
    static List<String> unlistedPermissions(
            File appManifest, SortedSet<String> requested, Set<String> listed, File mergeReports) {
        List<String> messages = new ArrayList<>();
        for (String name : requested) {
            if (!listed.contains(name)) {
                messages.add(
                        FailureMessage.of(
                                appManifest,
                                AppManifest.PERMISSION_PREFIX + MergedManifestRules.shownName(name),
                                "requested by the merged manifest but not listed. Remove it from"
                                        + " the module that declares it, or list it after review"
                                        + MergedManifestRules.reportHint(mergeReports)));
            }
        }
        return messages;
    }
}
