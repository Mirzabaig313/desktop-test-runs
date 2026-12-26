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
 * {@code checkAppManifest<Variant>}: the checks that depend on the variant, run as a transform of
 * its merged manifest. Every task that uses the merged manifest (each APK, bundle, universal APK,
 * install and the APKs extracted from a bundle) then runs this check first, whatever its name.
 *
 * <p>It checks the manifest again, that the variant's final application id is the manifest's
 * (no suffix, no flavour id, no id set by a variant callback), and that a build that is not
 * debuggable allows screenshots only when the manifest does. The merged manifest passes through
 * unchanged. A transform the app's own build file adds after this one, and the
 * {@code AndroidTest} APK, which has its own manifest, are not checked by this task.
 */
@DisableCachingByDefault(
        because = "It copies one small file; rerunning the check is cheaper than a cache entry")
public abstract class CheckAppVariantTask extends DefaultTask {
    /** Creates the task; Gradle instantiates it. */
    public CheckAppVariantTask() {}

    /**
     * The app's manifest. Absolute paths matter: the failure messages name the file.
     *
     * @return the manifest's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /**
     * The files whose presence reading the manifest checks ({@link AppManifest#getFilesChecked}).
     *
     * @return the files, present or not
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract ConfigurableFileCollection getFilesChecked();

    /**
     * The module's build file, named when the application id differs. Only its path is used.
     *
     * @return the build file
     */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /**
     * The variant's name, for the message.
     *
     * @return the name
     */
    @Input
    public abstract Property<String> getVariantName();

    /**
     * The variant's final application id, as AGP computes it from the DSL and variant callbacks.
     *
     * @return the id
     */
    @Input
    public abstract Property<String> getApplicationId();

    /**
     * Whether the variant is debuggable ({@code Component.getDebuggable()}).
     *
     * @return the setting
     */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * The variant's final {@code BuildConfig.ALLOW_SCREENSHOTS} value as written in the build
     * config: one element, or none when the variant has no such field. It is the Java expression
     * the app's activity reads, whether {@code -Pframebind.allowScreenshots=true}, a build type's
     * or a flavour's own {@code buildConfigField} set it.
     *
     * @return the value, or nothing
     */
    @Input
    public abstract ListProperty<String> getAllowScreenshotsField();

    /**
     * The list {@code checkPluginList} writes. The check does not read it: it is an input so that
     * every path that runs this check runs the plugin list's check first.
     *
     * @return the list's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getPluginList();

    /**
     * The merged manifest as the check receives it.
     *
     * @return the file
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getMergedManifestIn();

    /**
     * The merged manifest passed on, unchanged.
     *
     * @return the file
     */
    @OutputFile
    public abstract RegularFileProperty getMergedManifestOut();

    /**
     * Whether a final {@code ALLOW_SCREENSHOTS} value keeps screenshots blocked. The value is a
     * Java expression, and many expressions mean true ({@code !false}, {@code Boolean.TRUE}), so
     * the check fails closed: only an absent field or the text {@code false} blocks them.
     *
     * @param field the value, or nothing when the field is absent
     * @return true when screenshots stay blocked
     */
    static boolean blocksScreenshots(List<String> field) {
        return field.isEmpty() || field.get(0).strip().equals("false");
    }

    /** Runs the checks, then passes the merged manifest on. */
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
