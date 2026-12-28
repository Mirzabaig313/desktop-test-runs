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
 * {@code checkPackagedLibraries<Variant>} and {@code checkTestApkLibraries<Variant>}: every library
 * that an APK packages must be aligned for phones with 16 KB memory pages, wherever it comes from.
 * The module may have no jniLibs folder of its own.
 *
 * <p>The check reads the libraries before the Android plugin strips them. Stripping keeps the
 * alignment.
 */
public abstract class CheckPackagedLibrariesTask extends DefaultTask
        implements FailureOutput.Keeper {
    /** The key that a failure names. */
    static final String KEY = "LOAD segments";

    /** Called by Gradle. */
    public CheckPackagedLibrariesTask() {}

    /**
     * {@return the merged native libraries, {@code lib/<abi>/*.so}} The folder is missing when an
     * APK has no library, so this is not an input directory, which has to exist.
     */
    @InputFiles
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract DirectoryProperty getMergedLibraries();

    /** {@return whether the libraries belong to the AndroidTest APK} */
    @Input
    public abstract Property<Boolean> getTestApk();

    /** {@return the variant's name} */
    @Input
    public abstract Property<String> getVariantName();

    /**
     * {@return the absolute paths of all jniLibs folders} Read when the task runs, so that a folder
     * added late is seen.
     */
    @Input
    public abstract ListProperty<String> getJniLibsFolders();

    /**
     * {@return the plugin's own jniLibs folders, none for the AndroidTest APK} Read when the task
     * runs, since a build file can change the build folder late.
     */
    @Internal
    public abstract ListProperty<Directory> getPluginFolders();

    /** {@return the folder of the NDK that the module names} */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /** {@return the module's build file} Failures name it. */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /** {@return a file written when every library passes} Gradle can then skip an unchanged run. */
    @OutputFile
    public abstract RegularFileProperty getPassedMarker();

    /** Checks every packaged library. */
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

    /** One message for each library below {@code merged} that is not aligned, in path order. */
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

    /** Whether {@code folders} holds a path that is not one of {@code pluginFolders}. */
    static boolean holdsOwnFolder(List<String> folders, List<File> pluginFolders) {
        List<String> own = pluginFolders.stream().map(File::getAbsolutePath).toList();
        return folders.stream().anyMatch(folder -> !own.contains(folder));
    }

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
     * The {@code .so} files below {@code merged}. The folder may be missing for the AndroidTest APK
     * only, since the app always packages its Rust library.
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
