package dev.framebind.gradle;

import com.android.build.api.artifact.SingleArtifact;
import com.android.build.api.variant.AndroidTest;
import com.android.build.api.variant.ApplicationVariant;
import com.android.build.api.variant.BuildConfigField;
import com.android.build.api.variant.SourceDirectories;
import java.io.File;
import java.io.Serializable;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.api.artifacts.type.ArtifactTypeDefinition;
import org.gradle.api.file.Directory;
import org.gradle.api.file.FileCollection;
import org.gradle.api.file.RegularFile;
import org.gradle.api.provider.Provider;
import org.gradle.api.tasks.TaskProvider;

/**
 * Registers a module's check tasks. Those that change nothing are transforms of the merged
 * manifest, so that every task that uses the manifest runs them first.
 */
final class ManifestChecks {
    /** The type of a library's resource folder, as the Android plugin names it. */
    private static final String ANDROID_RES = "android-res";

    private final Project project;
    private final FramebindAppExtension extension;
    private final Provider<List<File>> filesChecked;
    private final TaskProvider<CheckPluginListTask> pluginList;

    ManifestChecks(
            Project project, FramebindAppExtension extension, Provider<List<File>> filesChecked) {
        this.project = project;
        this.extension = extension;
        this.filesChecked = filesChecked;
        this.pluginList = registerPluginListCheck();
    }

    TaskProvider<CheckPluginListTask> pluginList() {
        return pluginList;
    }

    private TaskProvider<CheckPluginListTask> registerPluginListCheck() {
        return project.getTasks()
                .register(
                        CheckPluginListTask.NAME,
                        CheckPluginListTask.class,
                        task -> {
                            task.setGroup("verification");
                            task.setDescription(
                                    "Fails when the plugin crates in the app's Rust library and"
                                            + " the manifest's plugin entries differ.");
                            task.getManifest().set(extension.getManifest());
                            task.getFilesChecked().from(filesChecked);
                            FailureOutput.configure(task, task.getName(), project.getLayout());
                            task.getPluginList()
                                    .set(
                                            project.getLayout()
                                                    .getBuildDirectory()
                                                    .file("framebind/plugins.txt"));
                        });
    }

    TaskProvider<CheckAppManifestTask> registerManifestCheck() {
        return project.getTasks()
                .register(
                        FramebindAppPlugin.CHECK_APP_MANIFEST,
                        CheckAppManifestTask.class,
                        task -> {
                            task.setGroup("verification");
                            task.setDescription(
                                    "Fails when the app's manifest has a key at fault.");
                            task.getManifest().set(extension.getManifest());
                            task.getFilesChecked().from(filesChecked);
                            task.getPassedMarker().set(passedMarker(task.getName()));
                        });
    }

    /** Registers {@code checkAppManifest<Variant>}. */
    void registerVariantCheck(ApplicationVariant variant) {
        TaskProvider<CheckAppVariantTask> check =
                project.getTasks()
                        .register(
                                FramebindAppPlugin.CHECK_APP_MANIFEST
                                        + capitalized(variant.getName()),
                                CheckAppVariantTask.class,
                                task -> {
                                    task.setGroup("verification");
                                    task.setDescription(
                                            "Fails when the variant's id or screenshot setting"
                                                    + " departs from the app's manifest.");
                                    task.getManifest().set(extension.getManifest());
                                    task.getFilesChecked().from(filesChecked);
                                    task.getBuildFile().set(project.getBuildFile());
                                    task.getVariantName().set(variant.getName());
                                    task.getApplicationId().set(variant.getApplicationId());
                                    task.getDebuggable().set(variant.getDebuggable());
                                    task.getAllowScreenshotsField()
                                            .set(allowScreenshotsField(variant));
                                    task.getPluginList()
                                            .set(
                                                    pluginList.flatMap(
                                                            CheckPluginListTask::getPluginList));
                                });
        variant.getArtifacts()
                .use(check)
                .wiredWithFiles(
                        CheckAppVariantTask::getMergedManifestIn,
                        CheckAppVariantTask::getMergedManifestOut)
                .toTransform(SingleArtifact.MERGED_MANIFEST.INSTANCE);
    }

    /**
     * Registers {@code checkPermissions<Variant>}, which writes {@code
     * build/reports/permissions/<Variant>.txt}.
     */
    void registerPermissionCheck(ApplicationVariant variant) {
        String name = capitalized(variant.getName());
        TaskProvider<CheckPermissionsTask> check =
                project.getTasks()
                        .register(
                                "checkPermissions" + name,
                                CheckPermissionsTask.class,
                                task -> {
                                    task.setGroup("verification");
                                    task.setDescription(
                                            "Fails when the "
                                                    + name
                                                    + " merged manifest requests a permission the"
                                                    + " app's manifest does not list.");
                                    task.getAppManifest().set(extension.getManifest());
                                    task.getFilesChecked().from(filesChecked);
                                    task.getMergeReports().set(mergeReports());
                                    task.getReport()
                                            .set(
                                                    project.getLayout()
                                                            .getBuildDirectory()
                                                            .file(
                                                                    "reports/permissions/"
                                                                            + name
                                                                            + ".txt"));
                                });
        variant.getArtifacts()
                .use(check)
                .wiredWithFiles(
                        CheckPermissionsTask::getMergedManifest,
                        CheckPermissionsTask::getMergedManifestOut)
                .toTransform(SingleArtifact.MERGED_MANIFEST.INSTANCE);
    }

    /** Registers {@code checkMergedManifest<Variant>}. */
    void registerMergedManifestCheck(ApplicationVariant variant) {
        String name = capitalized(variant.getName());
        TaskProvider<CheckMergedManifestTask> check =
                project.getTasks()
                        .register(
                                "checkMergedManifest" + name,
                                CheckMergedManifestTask.class,
                                task -> {
                                    task.setGroup("verification");
                                    task.setDescription(
                                            "Fails when the "
                                                    + name
                                                    + " merged manifest breaks a rule every"
                                                    + " Framebind app meets.");
                                    task.getDebuggable().set(variant.getDebuggable());
                                    task.getMergeReports().set(mergeReports());
                                    wireAppLaunchers(task, variant);
                                });
        variant.getArtifacts()
                .use(check)
                .wiredWithFiles(
                        CheckMergedManifestTask::getMergedManifestIn,
                        CheckMergedManifestTask::getMergedManifestOut)
                .toTransform(SingleArtifact.MERGED_MANIFEST.INSTANCE);
    }

    /**
     * Registers {@code checkFinalManifest<Variant>}. A transform that the app's build file adds
     * runs after the ones above, and this check sees its result.
     *
     * <p>The Android plugin has no public way to run a task before every user of an artifact, so
     * those tasks are named. The packaging tasks are named too, in case one of the others is
     * renamed.
     */
    void registerFinalManifestCheck(ApplicationVariant variant) {
        String name = capitalized(variant.getName());
        TaskProvider<CheckFinalManifestTask> check =
                registerFinalCheck(
                        "checkFinalManifest" + name,
                        "Fails when the "
                                + name
                                + " final merged manifest breaks a rule or requests an unlisted"
                                + " permission.",
                        variant,
                        variant.getArtifacts().get(SingleArtifact.MERGED_MANIFEST.INSTANCE),
                        false);
        Set<String> dependents = new HashSet<>(finalManifestConsumers(name));
        dependents.addAll(packagingTasks(name));
        dependOnByName(project, dependents, check);
    }

    /**
     * Registers {@code checkTestApkManifest<Variant>} when the variant has an AndroidTest APK, by
     * default the debug variant only.
     */
    void registerTestApkManifestCheck(ApplicationVariant variant) {
        AndroidTest androidTest = variant.getAndroidTest();
        if (androidTest == null) {
            return;
        }
        String name = capitalized(variant.getName());
        TaskProvider<CheckFinalManifestTask> check =
                registerFinalCheck(
                        "checkTestApkManifest" + name,
                        "Fails when the "
                                + name
                                + " AndroidTest APK's merged manifest exports a component, grants"
                                + " URI permissions, shares a user id, allows cleartext traffic,"
                                + " extracts native libraries or requests an unlisted permission.",
                        variant,
                        androidTest.getArtifacts().get(SingleArtifact.MERGED_MANIFEST.INSTANCE),
                        true);
        dependOnByName(
                project,
                Set.of("process" + name + "AndroidTestManifest", "package" + name + "AndroidTest"),
                check);
    }

    /** Registers {@code checkNetworkConfig<Variant>}. */
    void registerNetworkConfigCheck(ApplicationVariant variant) {
        String name = capitalized(variant.getName());
        SourceDirectories.Layered res = variant.getSources().getRes();
        if (res == null) {
            // The API allows null, but the Android plugin gives every application variant these
            // sources.
            throw new GradleException(
                    FailureMessage.of(
                            project.getBuildFile(),
                            "android.sourceSets.res",
                            "the variant has no res sources to find the network security config"
                                    + " and the data extraction rules in"));
        }
        Provider<RegularFile> mergedManifest =
                variant.getArtifacts().get(SingleArtifact.MERGED_MANIFEST.INSTANCE);
        FileCollection libraryResources = libraryResources(variant);
        Provider<List<String>> resourceFolders =
                res.getAll().map(new RustLibraryTasks.FolderPaths());
        TaskProvider<CheckNetworkConfigTask> check =
                project.getTasks()
                        .register(
                                "checkNetworkConfig" + name,
                                CheckNetworkConfigTask.class,
                                task -> {
                                    task.setGroup("verification");
                                    task.setDescription(
                                            "Fails when the "
                                                    + name
                                                    + " network security config allows clear text"
                                                    + " or trusts user-installed CAs, or its data"
                                                    + " extraction rules let data off the device.");
                                    task.getMergedManifest().set(mergedManifest);
                                    task.getAppManifest().set(extension.getManifest());
                                    task.getFilesChecked().from(filesChecked);
                                    task.getDebuggable().set(variant.getDebuggable());
                                    task.getResourceFolders().set(resourceFolders);
                                    task.getResourceFiles().from(res.getAll());
                                    task.getLibraryResources().from(libraryResources);
                                    task.getPassedMarker().set(passedMarker(task.getName()));
                                });
        Set<String> dependents = new HashSet<>(finalManifestConsumers(name));
        dependents.addAll(packagingTasks(name));
        dependOnByName(project, dependents, check);
    }

    private TaskProvider<CheckFinalManifestTask> registerFinalCheck(
            String taskName,
            String description,
            ApplicationVariant variant,
            Provider<RegularFile> mergedManifest,
            boolean testApk) {
        return project.getTasks()
                .register(
                        taskName,
                        CheckFinalManifestTask.class,
                        task -> {
                            task.setGroup("verification");
                            task.setDescription(description);
                            task.getMergedManifest().set(mergedManifest);
                            task.getAppManifest().set(extension.getManifest());
                            task.getFilesChecked().from(filesChecked);
                            task.getDebuggable().set(variant.getDebuggable());
                            task.getTestApk().set(testApk);
                            wireAppLaunchers(task, variant);
                            task.getMergeReports().set(mergeReports());
                            task.getPassedMarker().set(passedMarker(task.getName()));
                        });
    }

    /** Resolved when a task reads them. */
    private static FileCollection libraryResources(ApplicationVariant variant) {
        return variant.getRuntimeConfiguration()
                .getIncoming()
                .artifactView(
                        view ->
                                view.attributes(
                                        attributes ->
                                                attributes.attribute(
                                                        ArtifactTypeDefinition
                                                                .ARTIFACT_TYPE_ATTRIBUTE,
                                                        ANDROID_RES)))
                .getFiles();
    }

    private Provider<RegularFile> passedMarker(String taskName) {
        return project.getLayout()
                .getBuildDirectory()
                .file("framebind/" + taskName + "-passed.txt");
    }

    private static void wireAppLaunchers(AppLauncherInputs task, ApplicationVariant variant) {
        task.getSourceManifests().from(variant.getSources().getManifests().getAll());
        task.getNamespace().set(variant.getNamespace());
    }

    /**
     * Makes the tasks named in {@code dependents} depend on {@code check}, also those created
     * later.
     */
    static void dependOnByName(Project project, Set<String> dependents, TaskProvider<?> check) {
        project.getTasks()
                .configureEach(
                        task -> {
                            if (dependents.contains(task.getName())) {
                                task.dependsOn(check);
                            }
                        });
    }

    /**
     * The Android plugin's tasks that read a variant's final merged manifest, found with a dry run
     * of version 9.5.1. {@code variant} is capitalized.
     */
    static Set<String> finalManifestConsumers(String variant) {
        return Set.of(
                "process" + variant + "Manifest",
                "process" + variant + "ManifestForPackage",
                "processApplicationManifest" + variant + "ForBundle");
    }

    /**
     * The Android plugin's tasks that package or install a variant. {@code variant} is capitalized.
     */
    static Set<String> packagingTasks(String variant) {
        return Set.of(
                "package" + variant,
                "bundle" + variant,
                "package" + variant + "Bundle",
                "package" + variant + "UniversalApk",
                "install" + variant);
    }

    /** Where the Android plugin writes the reports of the manifest merger. */
    private Provider<Directory> mergeReports() {
        return project.getLayout().getBuildDirectory().dir("outputs/logs");
    }

    /** The final value of {@code ALLOW_SCREENSHOTS}, or an empty list when the field is absent. */
    private static Provider<List<String>> allowScreenshotsField(ApplicationVariant variant) {
        return variant.getBuildConfigFields()
                .map(
                        fields -> {
                            BuildConfigField<? extends Serializable> field =
                                    fields.get(AndroidSettings.ALLOW_SCREENSHOTS_FIELD);
                            return field == null
                                    ? List.of()
                                    : List.of(String.valueOf(field.getValue()));
                        });
    }

    static String capitalized(String name) {
        return Character.toUpperCase(name.charAt(0)) + name.substring(1);
    }
}
