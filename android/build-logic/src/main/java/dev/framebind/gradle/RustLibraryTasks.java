package dev.framebind.gradle;

import com.android.build.api.artifact.SingleArtifact;
import com.android.build.api.dsl.ApplicationExtension;
import com.android.build.api.variant.AndroidTest;
import com.android.build.api.variant.ApplicationVariant;
import com.android.build.api.variant.SourceDirectories;
import java.io.Serializable;
import java.util.Collection;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.api.Transformer;
import org.gradle.api.file.Directory;
import org.gradle.api.provider.Provider;
import org.gradle.api.tasks.TaskProvider;

/**
 * The tasks for a variant's native libraries. {@code buildRustLibrary<Variant>} and {@code
 * checkNativeLibrary<Variant>} run before the libraries are merged. {@code
 * checkPackagedLibraries<Variant>} and {@code checkTestApkLibraries<Variant>} run on the merged
 * ones before they are packaged. Cargo never runs while Gradle configures.
 */
final class RustLibraryTasks {
    private final Project project;
    private final FramebindAppExtension extension;
    private final TaskProvider<CheckPluginListTask> pluginList;
    private final List<String> abis;
    private final Provider<Directory> ndkDirectory;

    RustLibraryTasks(
            Project project,
            FramebindAppExtension extension,
            TaskProvider<CheckPluginListTask> pluginList,
            List<String> abis,
            Provider<Directory> ndkDirectory) {
        this.project = project;
        this.extension = extension;
        this.pluginList = pluginList;
        this.abis = abis;
        this.ndkDirectory = ndkDirectory;
    }

    /**
     * Leaves out folders such as {@code src/main/jniLibs}, so that a library left there by an older
     * build is never packaged.
     */
    static void clearSourceSetJniLibs(ApplicationExtension android) {
        android.getSourceSets().configureEach(set -> set.getJniLibs().getDirectories().clear());
    }

    /**
     * Registers the variant's tasks. The output of {@code checkNativeLibrary} is an empty folder
     * that is added to the jniLibs, which makes the merge depend on the check.
     */
    void register(ApplicationVariant variant) {
        String name = ManifestChecks.capitalized(variant.getName());
        TaskProvider<BuildRustLibraryTask> build = registerBuild(variant, name);
        SourceDirectories.Layered jniLibs = variant.getSources().getJniLibs();
        if (jniLibs == null) {
            // The API allows null, but the Android plugin gives every application variant these
            // sources.
            throw new GradleException(
                    FailureMessage.of(
                            project.getBuildFile(),
                            "android.sourceSets.jniLibs",
                            "the variant has no jniLibs sources to add the Rust library to"));
        }
        refuseStaticJniLibs(variant, jniLibs);
        TaskProvider<CheckNativeLibraryTask> check = registerCheck(variant, name, build);
        jniLibs.addGeneratedSourceDirectory(build, BuildRustLibraryTask::getOutputDir);
        jniLibs.addGeneratedSourceDirectory(check, CheckNativeLibraryTask::getGate);
        TaskProvider<CheckPackagedLibrariesTask> packaged =
                registerPackagedCheck(
                        "checkPackagedLibraries" + name,
                        "Fails when a native library the "
                                + name
                                + " variant packages is not aligned for 16 KB memory pages, or"
                                + " its jniLibs hold a folder of their own.",
                        variant.getArtifacts().get(SingleArtifact.MERGED_NATIVE_LIBS.INSTANCE),
                        false);
        packaged.configure(
                task -> {
                    task.getVariantName().set(variant.getName());
                    task.getJniLibsFolders().set(jniLibs.getAll().map(new FolderPaths()));
                    task.getPluginFolders().add(cargoOutput(variant));
                    task.getPluginFolders().add(gate(variant));
                });
        ManifestChecks.dependOnByName(project, ManifestChecks.packagingTasks(name), packaged);
        registerTestApkCheck(variant, name);
    }

    /**
     * The AndroidTest APK can get libraries from its dependencies only, so any folder of its own is
     * refused as well.
     */
    private void registerTestApkCheck(ApplicationVariant variant, String name) {
        AndroidTest androidTest = variant.getAndroidTest();
        if (androidTest == null) {
            return;
        }
        SourceDirectories.Layered jniLibs = androidTest.getSources().getJniLibs();
        if (jniLibs == null) {
            // Null is allowed by the API, but does not happen today.
            throw new GradleException(
                    FailureMessage.of(
                            project.getBuildFile(),
                            "android.sourceSets.jniLibs",
                            "the AndroidTest APK has no jniLibs sources to check"));
        }
        TaskProvider<CheckPackagedLibrariesTask> check =
                registerPackagedCheck(
                        "checkTestApkLibraries" + name,
                        "Fails when a native library the "
                                + name
                                + " AndroidTest APK packages is not aligned for 16 KB memory"
                                + " pages, or its jniLibs hold a folder of their own.",
                        androidTest
                                .getArtifacts()
                                .get(SingleArtifact.MERGED_NATIVE_LIBS.INSTANCE),
                        true);
        check.configure(
                task -> {
                    task.getVariantName().set(variant.getName());
                    task.getJniLibsFolders().set(jniLibs.getAll().map(new FolderPaths()));
                });
        ManifestChecks.dependOnByName(
                project,
                Set.of("package" + name + "AndroidTest", "install" + name + "AndroidTest"),
                check);
    }

    /**
     * Refuses a {@code jniLibs.srcDir(...)} in the build file, while Gradle configures. A folder
     * that a later {@code onVariants} callback adds is refused by {@code
     * checkPackagedLibraries<Variant>}.
     */
    private void refuseStaticJniLibs(
            ApplicationVariant variant, SourceDirectories.Layered jniLibs) {
        if (!new FolderPaths().transform(jniLibs.getStatic().get()).isEmpty()) {
            throw CheckPackagedLibrariesTask.ownJniLibsFolder(
                    project.getBuildFile(), variant.getName(), false);
        }
    }

    /** The absolute paths of all jniLibs folders. Serializable for the configuration cache. */
    static final class FolderPaths
            implements Transformer<List<String>, List<Collection<Directory>>>, Serializable {
        private static final long serialVersionUID = 1L;

        @Override
        public List<String> transform(List<Collection<Directory>> layers) {
            return layers.stream()
                    .flatMap(Collection::stream)
                    .map(folder -> folder.getAsFile().getAbsolutePath())
                    .toList();
        }
    }

    private Provider<Directory> cargoOutput(ApplicationVariant variant) {
        return project.getLayout().getBuildDirectory().dir("jniLibs/" + variant.getName());
    }

    private Provider<Directory> gate(ApplicationVariant variant) {
        return project.getLayout()
                .getBuildDirectory()
                .dir("framebind/native-library-gate/" + variant.getName());
    }

    private TaskProvider<CheckPackagedLibrariesTask> registerPackagedCheck(
            String taskName,
            String description,
            Provider<Directory> mergedLibraries,
            boolean testApk) {
        return project.getTasks()
                .register(
                        taskName,
                        CheckPackagedLibrariesTask.class,
                        task -> {
                            task.setGroup("verification");
                            task.setDescription(description);
                            task.getBuildFile().set(project.getBuildFile());
                            FailureOutput.configure(task, task.getName(), project.getLayout());
                            task.getMergedLibraries().set(mergedLibraries);
                            task.getTestApk().set(testApk);
                            task.getNdkDirectory().set(ndkDirectory);
                            task.getPassedMarker()
                                    .set(
                                            project.getLayout()
                                                    .getBuildDirectory()
                                                    .file(
                                                            "framebind/"
                                                                    + task.getName()
                                                                    + "-passed.txt"));
                        });
    }

    private TaskProvider<BuildRustLibraryTask> registerBuild(
            ApplicationVariant variant, String name) {
        return project.getTasks()
                .register(
                        "buildRustLibrary" + name,
                        BuildRustLibraryTask.class,
                        task -> {
                            task.setGroup("build");
                            task.setDescription(
                                    "Builds the app's Rust library for the " + name + " variant.");
                            task.getManifest().set(extension.getManifest());
                            task.getPluginList()
                                    .set(pluginList.flatMap(CheckPluginListTask::getPluginList));
                            task.getAbis().set(abis);
                            task.getDebuggable().set(variant.getDebuggable());
                            task.getNdkDirectory().set(ndkDirectory);
                            task.getOutputDir().set(cargoOutput(variant));
                            task.getBuildFile().set(project.getBuildFile());
                            // Absent unless the build passes them.
                            task.getForgeWrapper()
                                    .set(
                                            project.getProviders()
                                                    .gradleProperty(
                                                            BuildRustLibraryTask
                                                                    .FORGE_WRAPPER_PROPERTY));
                            task.getForgePlugin()
                                    .set(
                                            project.getProviders()
                                                    .gradleProperty(
                                                            BuildRustLibraryTask
                                                                    .FORGE_PLUGIN_PROPERTY));
                        });
    }

    private TaskProvider<CheckNativeLibraryTask> registerCheck(
            ApplicationVariant variant, String name, TaskProvider<BuildRustLibraryTask> build) {
        return project.getTasks()
                .register(
                        "checkNativeLibrary" + name,
                        CheckNativeLibraryTask.class,
                        task -> {
                            task.setGroup("verification");
                            task.setDescription(
                                    "Fails when the "
                                            + name
                                            + " Rust library lacks the host's JNI entry point or"
                                            + " is not aligned for 16 KB memory pages.");
                            task.getManifest().set(extension.getManifest());
                            task.getBuildFile().set(project.getBuildFile());
                            FailureOutput.configure(task, task.getName(), project.getLayout());
                            task.getLibraries()
                                    .set(build.flatMap(BuildRustLibraryTask::getOutputDir));
                            task.getAbis().set(abis);
                            task.getNdkDirectory().set(ndkDirectory);
                            task.getGate().set(gate(variant));
                        });
    }
}
