package dev.framebind.gradle;

import java.io.File;
import java.util.List;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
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
 * {@code checkAppManifest<Variant>}: checks that the variant's application id is the one in the
 * app's manifest, and that a build that is not debuggable allows screenshots only when the manifest
 * does. It passes the merged manifest on unchanged, so every task that uses it runs this check
 * first.
 */
@DisableCachingByDefault(
        because = "It copies one small file; rerunning the check is cheaper than a cache entry")
public abstract class CheckAppVariantTask extends DefaultTask {
    /** Called by Gradle. */
    public CheckAppVariantTask() {}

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

    /** {@return the module's build file} Failures name it. */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /** {@return the variant's name} */
    @Input
    public abstract Property<String> getVariantName();

    /** {@return the variant's final application id} */
    @Input
    public abstract Property<String> getApplicationId();

    /** {@return whether the variant is debuggable} */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * {@return the value of {@code BuildConfig.ALLOW_SCREENSHOTS}, a Java expression, or an empty
     * list}
     */
    @Input
    public abstract ListProperty<String> getAllowScreenshotsField();

    /**
     * {@return the list from {@code checkPluginList}} An input only so that its check runs first.
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getPluginList();

    /** {@return the merged manifest} */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getMergedManifestIn();

    /** {@return the merged manifest, passed on unchanged} */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /**
     * Whether the field keeps screenshots blocked. Many Java expressions mean true, such as {@code
     * !false}, so only an absent field or the text {@code false} counts.
     */
    static boolean blocksScreenshots(List<String> field) {
        return field.isEmpty() || field.get(0).strip().equals("false");
    }

    /** Runs the checks and passes the merged manifest on. */
    @TaskAction
    public void check() {
        File file = getManifest().get().getAsFile();
        AppManifest manifest = AppManifest.read(file);
        if (!manifest.getApplicationId().equals(getApplicationId().get())) {
            throw new GradleException(
                    FailureMessage.of(
                            getBuildFile().get().getAsFile(),
                            "applicationId",
                            "the "
                                    + getVariantName().get()
                                    + " variant's final application id differs from "
                                    + AppManifest.APPLICATION_ID
                                    + " in the app's manifest; remove the variant's"
                                    + " applicationIdSuffix or its own applicationId"));
        }
        if (!getDebuggable().get()
                && !manifest.allowsScreenshots()
                && !blocksScreenshots(getAllowScreenshotsField().get())) {
            throw new GradleException(
                    FailureMessage.of(
                            file,
                            AppManifest.ALLOW_SCREENSHOTS,
                            "this app allows no screenshots in a build that is not debuggable;"
                                    + " drop --allow-screenshots or the build's"
                                    + " ALLOW_SCREENSHOTS field"));
        }
        TaskFiles.copy(
                getMergedManifestIn().get().getAsFile(),
                getMergedManifestOut().get().getAsFile(),
                "mergedManifestOut");
    }
}
