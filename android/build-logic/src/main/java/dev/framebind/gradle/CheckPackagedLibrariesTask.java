package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Stream;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.Directory;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;

/**
 * {@code checkPackagedLibraries<Variant>} and {@code checkTestApkLibraries<Variant>}: every
 * {@code .so} the variant's APK, or its AndroidTest APK, packages, whatever its source (the app's
 * Rust library, a library module's or an AAR's {@code jni/} folder, a test dependency's), must have
 * {@code LOAD} segments aligned to 16 KB or more (the NDK's {@code llvm-readelf -lW}), so it loads
 * on phones with 16 KB memory pages. It reads the component's merged native libraries through
 * AGP's public artifact {@code SingleArtifact.MERGED_NATIVE_LIBS}, the folder AGP strips and
 * packages. The packaging tasks depend on it by name, as on the final manifest check. The
 * entry-point check stays on the app's own library ({@link CheckNativeLibraryTask}). It fails
 * first when the component's final jniLibs sources hold a folder of their own
 * ({@link #holdsOwnFolder}).
 *
 * <p>The check reads the libraries before AGP's strip step, and the APK holds the stripped copies.
 * It relies on {@code llvm-strip} keeping each program header's {@code p_align}: stripping removes
 * sections and symbols, not segments. A TestKit case reads the stripped copies of AGP 9.5.1 with
 * NDK 30 and finds the alignment kept, for a 16 KB and a 4 KB library.
 */
public abstract class CheckPackagedLibrariesTask extends DefaultTask
        implements FailureOutput.Keeper {
    /** The key a failure names: the library's program headers. */
    static final String KEY = "LOAD segments";

    /** Creates the task; Gradle instantiates it. */
    public CheckPackagedLibrariesTask() {}

    /**
     * The component's merged native libraries, {@code lib/<abi>/*.so}. AGP writes no folder when
     * the component has no library (an AndroidTest APK without a native test dependency), so this
     * is input files, not an input directory, which Gradle requires to exist; the check decides
     * what a missing folder means ({@link #problems}).
     *
     * @return the folder
     */
    @InputFiles
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract DirectoryProperty getMergedLibraries();

    /**
     * Whether the libraries are the AndroidTest APK's, which names their source in a failure.
     *
     * @return true for the AndroidTest APK
     */
    @Input
    public abstract Property<Boolean> getTestApk();

    /**
     * The variant's name, for a failure.
     *
     * @return the name
     */
    @Input
    public abstract Property<String> getVariantName();

    /**
     * The absolute paths of the component's final jniLibs folders, static and generated, read
     * when the task runs: a folder that a build file's {@code onVariants} callback adds after the
     * plugin's is there by then ({@link RustLibraryTasks.FolderPaths}).
     *
     * @return the paths
     */
    @Input
    public abstract ListProperty<String> getJniLibsFolders();

    /**
     * The plugin's own jniLibs folders, the Cargo output and the native check's gate; none for
     * the AndroidTest APK. Read when the task runs, so a build directory a build file changes late
     * is the one used. Their paths are in {@link #getJniLibsFolders}, the input.
     *
     * @return the folders
     */
    @Internal
    public abstract ListProperty<Directory> getPluginFolders();

    /**
     * The NDK of the module's {@code ndkVersion}, from AGP, which holds {@code llvm-readelf}.
     *
     * @return the NDK's folder
     */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /**
     * The module's build file, named with {@code ndkVersion} when the NDK lacks
     * {@code llvm-readelf}. Only its path is used.
     *
     * @return the build file
     */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /**
     * Written when every library passes, so Gradle can skip an unchanged rerun.
     *
     * @return the file
     */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Checks every packaged library's alignment. */
    @TaskAction
    public void check() {
        File marker = getPassedMarker().get().getAsFile();
        TaskFiles.delete(marker, "passedMarker");
        FailureOutput failures = clearFailureOutput();
        List<File> pluginFolders =
                getPluginFolders().get().stream().map(Directory::getAsFile).toList();
        if (holdsOwnFolder(getJniLibsFolders().get(), pluginFolders)) {
            throw ownJniLibsFolder(
                    getBuildFile().get().getAsFile(), getVariantName().get(), getTestApk().get());
        }
        File readelf =
                Executables.llvmReadelf(
                        getBuildFile().get().getAsFile(), getNdkDirectory().get().getAsFile());
        List<String> problems =
                problems(
                        getMergedLibraries().get().getAsFile(),
                        readelf,
                        failures,
                        getTestApk().get());
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
        TaskFiles.write(marker, "passedMarker", "passed\n");
    }

    /**
     * One failure per {@code .so} under {@code merged} that is not aligned for 16 KB memory
     * pages, in path order.
     *
     * @param merged the merged native libraries
     * @param readelf the NDK's {@code llvm-readelf}
     * @param failures where a failed run's output is kept
     * @param testApk whether the libraries are the AndroidTest APK's
     * @return the messages, empty when every library passes
     */
    static List<String> problems(
            File merged, File readelf, FailureOutput failures, boolean testApk) {
        List<String> problems = new ArrayList<>();
        for (File library : libraries(merged, testApk)) {
            String headers =
                    CheckNativeLibraryTask.toolOutput(
                            new CheckNativeLibraryTask.Blame(library, KEY),
                            readelf,
                            List.of("-lW"),
                            library,
                            CheckNativeLibraryTask.TOOL_LIMITS,
                            failures);
            if (!CheckNativeLibraryTask.alignedFor16KbPages(headers)) {
                problems.add(
                        FailureMessage.of(
                                library,
                                KEY,
                                "not aligned for 16 KB memory pages: llvm-readelf -lW shows no LOAD"
                                        + " segment, or one aligned to less than 0x4000; "
                                        + (testApk ? TEST_APK_SOURCES : APP_SOURCES)
                                        + ": link it with -Wl,-z,max-page-size=16384 or remove"
                                        + " it"));
            }
        }
        return problems;
    }

    /**
     * Whether {@code folders} holds a path that is not one of {@code pluginFolders}, compared as
     * spelled: a path that names a plugin folder another way counts as a folder of its own. Gradle
     * normalizes a {@code Directory}'s path, so the plugin's folders arrive in one spelling.
     *
     * @param folders the absolute paths of a component's jniLibs folders
     * @param pluginFolders the plugin's own folders
     * @return whether a folder of its own is there
     */
    static boolean holdsOwnFolder(List<String> folders, List<File> pluginFolders) {
        List<String> own = pluginFolders.stream().map(File::getAbsolutePath).toList();
        return folders.stream().anyMatch(folder -> !own.contains(folder));
    }

    /**
     * The failure for a component whose jniLibs hold a folder of their own.
     *
     * @param buildFile the module's build file
     * @param variant the variant's name
     * @param testApk whether the folder is in the variant's AndroidTest APK
     * @return the exception
     */
    static GradleException ownJniLibsFolder(File buildFile, String variant, boolean testApk) {
        return new GradleException(
                FailureMessage.of(
                        buildFile,
                        "android.sourceSets.jniLibs",
                        testApk
                                ? "the "
                                        + variant
                                        + " AndroidTest APK has a jniLibs folder of its own; its"
                                        + " native libraries come only from its dependencies, so"
                                        + " remove the folder from jniLibs"
                                : "the "
                                        + variant
                                        + " variant has a jniLibs folder of its own; the app"
                                        + " module packages only the Rust library the plugin"
                                        + " builds, so remove the folder from jniLibs"));
    }

    private static final String APP_SOURCES =
            "the library comes from the app's crate, a library module or a dependency's AAR";

    private static final String TEST_APK_SOURCES =
            "the library comes from a test dependency of the AndroidTest APK, or from the app's"
                    + " packaging.jniLibs.testOnly";

    /**
     * The {@code .so} files under {@code merged}. A missing folder holds none for the AndroidTest
     * APK, which AGP gives no folder when it has no library; for the app it fails, as the app
     * always packages its Rust library.
     */
    private static List<File> libraries(File merged, boolean testApk) {
        if (testApk && !merged.exists()) {
            return List.of();
        }
        try (Stream<Path> files = Files.walk(merged.toPath())) {
            return files.filter(Files::isRegularFile)
                    .filter(path -> path.getFileName().toString().endsWith(".so"))
                    .sorted()
                    .map(Path::toFile)
                    .toList();
        } catch (IOException | UncheckedIOException e) {
            throw new GradleException(
                    FailureMessage.of(merged, KEY, "the merged native libraries cannot be listed"),
                    e);
        }
    }
}
