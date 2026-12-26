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
 * Registers a variant's Rust library tasks: {@code buildRustLibrary<Variant>}, after
 * {@code checkPluginList}, then {@code checkNativeLibrary<Variant>}, both ahead of the variant's
 * jniLibs merge, {@code checkPackagedLibraries<Variant>} on every merged library, ahead of the
 * packaging tasks, and {@code checkTestApkLibraries<Variant>} on every library of the variant's
 * AndroidTest APK, ahead of its packaging and install. A variant or AndroidTest APK whose jniLibs
 * hold a folder of their own is refused. Nothing runs Cargo while Gradle configures, so a task
 * that needs no library (the unit tests of {@code :host}) runs neither.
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
     * Leaves every source set's own jniLibs folders out ({@code src/main/jniLibs},
     * {@code src/debug/jniLibs}, ...), so a library an older build left there is never packaged;
     * the only libraries are the ones the Cargo task builds.
     *
     * @param android the module's Android settings
     */
    static void clearSourceSetJniLibs(ApplicationExtension android) {
        android.getSourceSets().configureEach(set -> set.getJniLibs().getDirectories().clear());
    }

    /**
     * Registers the variant's two tasks and adds their output folders to its jniLibs: the
     * libraries, and the check's empty folder, which makes the merge depend on the check.
     *
     * @param variant the variant
     */
    void register(ApplicationVariant variant) {
        String name = ManifestChecks.capitalized(variant.getName());
        TaskProvider<BuildRustLibraryTask> build = registerBuild(variant, name);
        SourceDirectories.Layered jniLibs = variant.getSources().getJniLibs();
        if (jniLibs == null) {
            // No test reaches this: AGP 9.5.1 gives every application variant jniLibs sources;
            // the API declares the value nullable, so a later AGP that drops them fails here.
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
     * Registers {@code checkTestApkLibraries<Variant>} when the variant has an AndroidTest APK:
     * that APK's own merged native libraries, which a test dependency adds to; the tasks that
     * package and install that APK depend on it by name. The test source sets' own jniLibs
     * folders are cleared as the app's are ({@link #clearSourceSetJniLibs}), and the check refuses
     * any folder in the APK's final jniLibs, so its libraries come only from its dependencies.
     */
    private void registerTestApkCheck(ApplicationVariant variant, String name) {
        AndroidTest androidTest = variant.getAndroidTest();
        if (androidTest == null) {
            return;
        }
        SourceDirectories.Layered jniLibs = androidTest.getSources().getJniLibs();
        if (jniLibs == null) {
            // No test reaches this: AGP 9.5.1 gives every AndroidTest component jniLibs sources;
            // the API declares the value nullable, so a later AGP that drops them fails here.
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
     * Fails when the variant's jniLibs hold a folder of their own, such as a
     * {@code jniLibs.srcDir(...)} the build file adds after the plugin cleared the source sets':
     * the only libraries of the app module are the ones the Cargo task builds and the check reads.
     * This fails while Gradle configures. A folder, static or generated, that a later
     * {@code onVariants} callback adds is not there yet; {@code checkPackagedLibraries<Variant>}
     * reads the final folders and refuses it before packaging
     * ({@link CheckPackagedLibrariesTask#holdsOwnFolder}).
     */
    private void refuseStaticJniLibs(
            ApplicationVariant variant, SourceDirectories.Layered jniLibs) {
        if (!new FolderPaths().transform(jniLibs.getStatic().get()).isEmpty()) {
            throw CheckPackagedLibrariesTask.ownJniLibsFolder(
                    project.getBuildFile(), variant.getName(), false);
        }
    }

    /**
     * The absolute paths of a component's jniLibs folders, every layer. Serializable, so the
     * configuration cache keeps the mapped provider of a generated folder's producer and maps it
     * when the task runs.
     */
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

    /** {@code build/jniLibs/<variant>}, the Cargo task's output. */
    private Provider<Directory> cargoOutput(ApplicationVariant variant) {
        return project.getLayout().getBuildDirectory().dir("jniLibs/" + variant.getName());
    }

    /** {@code build/framebind/native-library-gate/<variant>}, the native check's output. */
    private Provider<Directory> gate(ApplicationVariant variant) {
        return project.getLayout()
                .getBuildDirectory()
                .dir("framebind/native-library-gate/" + variant.getName());
    }

    /** A {@link CheckPackagedLibrariesTask} on {@code mergedLibraries}. */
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

    /** {@code buildRustLibrary<Variant>}, after {@code checkPluginList} through its list. */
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
                            // The build's own properties (-P, the root's gradle.properties):
                            // absent for every app unless its build asks for forge.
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

    /** {@code checkNativeLibrary<Variant>}, on the libraries {@code build} makes. */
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
