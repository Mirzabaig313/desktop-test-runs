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
 * Registers a module's check tasks, each wired to the app's manifest and to the files whose
 * presence reading the manifest checks, so every check is up to date until one of them changes.
 */
final class ManifestChecks {
    /** The artifact type of an Android library's resource folder, as AGP's resource merge reads. */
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

    /**
     * The module's {@code checkPluginList}, which the Cargo task runs after.
     *
     * @return the task
     */
    TaskProvider<CheckPluginListTask> pluginList() {
        return pluginList;
    }

    /** Registers the module's {@code checkPluginList}, which every variant check depends on. */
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

    /**
     * Registers the module's {@code checkAppManifest}.
     *
     * @return the task
     */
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

    /**
     * Registers {@code checkAppManifest<Variant>} and makes it a transform of the variant's
     * merged manifest, so every consumer of that manifest runs it first.
     *
     * @param variant the variant
     */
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
     * Registers {@code checkPermissions<Variant>}, whose report is
     * {@code build/reports/permissions/<Variant>.txt}, and makes it a transform of the variant's
     * merged manifest, so every consumer of that manifest runs it first.
     *
     * @param variant the variant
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

    /**
     * Registers {@code checkMergedManifest<Variant>} and makes it a transform of the variant's
     * merged manifest, so every consumer of that manifest runs it first.
     *
     * @param variant the variant
     */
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
     * Registers {@code checkFinalManifest<Variant>}, which reads the variant's final merged
     * manifest, and makes the AGP tasks that consume that manifest depend on it. A transform that
     * the app's build file or a later plugin adds runs after the plugin's own transforms; this
     * check sees its output.
     *
     * <p>AGP 9.5.1 has no public way to order a task before every consumer of an artifact, so the
     * consumers are named: {@link #finalManifestConsumers}. The packaging tasks are named too
     * ({@link #packagingTasks}), so an artifact is still stopped if AGP renames a consumer. The
     * tests read each named task's own dependencies, and dry-run each packaging task.
     *
     * @param variant the variant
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
        dependOnByName(dependents, check);
    }

    /**
     * Registers {@code checkTestApkManifest<Variant>} when the variant has an {@code AndroidTest}
     * APK: that APK's final merged manifest, read with its own rules and the app's permission list.
     * The tasks that process and package that manifest depend on it by name, as for
     * {@link #registerFinalManifestCheck}. AGP 9.5.1 builds a test APK for the debug variant
     * only by default ({@code testBuildType} moves it to another build type).
     *
     * @param variant the variant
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
                Set.of("process" + name + "AndroidTestManifest", "package" + name + "AndroidTest"),
                check);
    }

    /**
     * Registers {@code checkNetworkConfig<Variant>} on the variant's final merged manifest and its
     * resources, and makes the AGP tasks that consume that manifest and the packaging tasks depend
     * on it by name, as for {@link #registerFinalManifestCheck}. The libraries' resources are the
     * {@code android-res} artifacts of the variant's runtime classpath, the type AGP's own
     * resource merge reads.
     *
     * @param variant the variant
     */
    void registerNetworkConfigCheck(ApplicationVariant variant) {
        String name = capitalized(variant.getName());
        SourceDirectories.Layered res = variant.getSources().getRes();
        if (res == null) {
            // No test reaches this: AGP 9.5.1 gives every application variant res sources; the
            // API declares the value nullable, so a later AGP that drops them fails here.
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
        dependOnByName(dependents, check);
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

    /** The resource folders of the variant's libraries, resolved when a task reads them. */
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

    /** {@code build/framebind/<task>-passed.txt}, a check's marker. */
    private Provider<RegularFile> passedMarker(String taskName) {
        return project.getLayout()
                .getBuildDirectory()
                .file("framebind/" + taskName + "-passed.txt");
    }

    /** The app module's own source manifests and namespace, read lazily. */
    private static void wireAppLaunchers(AppLauncherInputs task, ApplicationVariant variant) {
        task.getSourceManifests().from(variant.getSources().getManifests().getAll());
        task.getNamespace().set(variant.getNamespace());
    }

    /**
     * Makes each task named in {@code dependents} depend on {@code check}, as the task is
     * created.
     */
    private void dependOnByName(Set<String> dependents, TaskProvider<?> check) {
        dependOnByName(project, dependents, check);
    }

    /**
     * Makes each task of {@code project} named in {@code dependents} depend on {@code check}, as
     * the task is created.
     *
     * @param project the app module
     * @param dependents the tasks' names
     * @param check the check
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
     * The AGP 9.5.1 tasks that read a variant's final merged manifest, found by a dry run of
     * {@code assemble}, {@code bundle}, {@code package<Variant>UniversalApk} and {@code install}:
     * the manifest for resources, the one packaged into an APK, and the one for a bundle.
     *
     * @param variant the variant's name, capitalized
     * @return the task names
     */
    static Set<String> finalManifestConsumers(String variant) {
        return Set.of(
                "process" + variant + "Manifest",
                "process" + variant + "ManifestForPackage",
                "processApplicationManifest" + variant + "ForBundle");
    }

    /**
     * The AGP 9.5.1 tasks that make or install a variant's artifact: its APK, its bundle, the
     * bundle's packaging, the universal APK from the bundle, and the install.
     *
     * @param variant the variant's name, capitalized
     * @return the task names
     */
    static Set<String> packagingTasks(String variant) {
        return Set.of(
                "package" + variant,
                "bundle" + variant,
                "package" + variant + "Bundle",
                "package" + variant + "UniversalApk",
                "install" + variant);
    }

    /** {@code build/outputs/logs}, where AGP writes each variant's manifest merger report. */
    private Provider<Directory> mergeReports() {
        return project.getLayout().getBuildDirectory().dir("outputs/logs");
    }

    /** The final build-config value of {@code ALLOW_SCREENSHOTS}: one element, none when absent. */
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
