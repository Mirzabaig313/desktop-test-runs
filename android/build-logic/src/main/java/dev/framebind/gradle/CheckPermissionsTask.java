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
 * {@code checkPermissions<Variant>}: fails when a variant's merged manifest requests a permission
 * that no {@code permission.*} key of the app's manifest lists. The merged manifest holds every
 * permission the app, its plugins and their libraries declare, so none arrives unreviewed. A
 * transform the app's own build file or a later plugin adds after this one is seen by
 * {@link CheckFinalManifestTask}. The {@code AndroidTest} APK has its own manifest, whose
 * permissions {@code checkTestApkManifest<Variant>} checks against the same list.
 */
@DisableCachingByDefault(
        because = "Its output is a short report; rerunning the check is cheaper than a cache entry")
public abstract class CheckPermissionsTask extends DefaultTask {
    /** Creates the task; Gradle instantiates it. */
    public CheckPermissionsTask() {}

    /**
     * The variant's merged {@code AndroidManifest.xml}.
     *
     * @return the merged manifest
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getMergedManifest();

    /**
     * The app's manifest, whose {@code permission.*} keys are the list. Absolute paths matter:
     * the failure names the file.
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
     * The folder of AGP's manifest merger reports, named in the failure's hint. Only its path
     * is used.
     *
     * @return the folder
     */
    @Internal
    public abstract DirectoryProperty getMergeReports();

    /**
     * The merged manifest passed on, unchanged: the task transforms the variant's merged manifest,
     * so every task that uses it (each APK, bundle, universal APK, install and the APKs extracted
     * from a bundle) runs the check first, whatever its name.
     *
     * @return the file
     */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /**
     * The requested permissions, one per line, written when the check passes.
     *
     * @return the report file
     */
    @OutputFile
    public abstract RegularFileProperty getReport();

    /** Compares the requested permissions with the listed ones; writes the report. */
    @TaskAction
    public void check() {
        // A report on disk is from a passing run of these inputs, never an older one.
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
     * One failure message per requested permission that is not listed.
     *
     * @param appManifest the app's manifest, named in each message
     * @param requested the permissions the merged manifest requests
     * @param listed the permissions the app's manifest lists
     * @param mergeReports the folder of AGP's manifest merger reports, named in a hint
     * @return the messages, empty when every requested permission is listed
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
