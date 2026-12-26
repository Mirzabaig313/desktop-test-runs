package dev.framebind.gradle;

import com.android.build.api.variant.ApplicationVariant;
import com.android.build.api.variant.SourceDirectories;
import com.android.build.api.variant.UnitTest;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.stream.Collectors;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.api.artifacts.Configuration;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.OutputDirectory;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.api.tasks.TaskProvider;
import org.gradle.work.DisableCachingByDefault;

/**
 * {@code generatePluginMetadata<Variant>}: writes the Kotlin of {@link PluginMetadataSource} into
 * the variant's unit-test sources, from the manifest's plugin entries and the list
 * {@code checkPluginList} wrote, so the channel, limit and flag of each plugin crate's
 * {@code [package.metadata.framebind]} are in the unit tests as constants and a generated test
 * compares them with the constants of each plugin's Kotlin class. It generates nothing else: the
 * plugin list stays in the app's {@code HostActivity.plugins}, which {@code checkPluginList}
 * checks.
 */
@DisableCachingByDefault(because = "Its output is two small files; rewriting them is cheap")
public abstract class GeneratePluginMetadataTask extends DefaultTask {
    /** The task's name before the variant's name. */
    public static final String NAME_PREFIX = "generatePluginMetadata";

    /** Creates the task; Gradle instantiates it. */
    public GeneratePluginMetadataTask() {}

    /**
     * The app's manifest, for the plugin entries' classes. Absolute paths matter: the failure
     * messages name the file.
     *
     * @return the manifest's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /**
     * The plugin crates with their metadata, which {@code checkPluginList} wrote; reading it makes
     * this task run after that check.
     *
     * @return the list's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getPluginList();

    /**
     * The package of the generated files: the module's namespace.
     *
     * @return the package name
     */
    @Input
    public abstract Property<String> getPackageName();

    /**
     * The module's Gradle path, named in the failure for a missing JUnit.
     *
     * @return the path
     */
    @Input
    public abstract Property<String> getModulePath();

    /**
     * {@code group:name} of every module the variant's unit-test compile configuration declares;
     * the task needs JUnit among them when the manifest has a plugin entry.
     *
     * @return the modules, sorted
     */
    @Input
    public abstract ListProperty<String> getUnitTestDependencies();

    /**
     * The folder the Kotlin goes in; it is the unit-test source set's generated folder.
     *
     * @return the folder
     */
    @OutputDirectory
    public abstract DirectoryProperty getOutputDir();

    /** Writes the constants, the check and the test; with no plugin entry it writes none. */
    @TaskAction
    public void generate() {
        File out = getOutputDir().get().getAsFile();
        TaskFiles.deleteFolder(out, "outputDir");
        TaskFiles.makeFolder(out, "outputDir");
        File manifestFile = getManifest().get().getAsFile();
        List<PluginMetadataSource.Plugin> plugins =
                PluginMetadataSource.join(
                        manifestFile,
                        AppManifest.read(manifestFile).getPluginClasses(),
                        readPluginList(getPluginList().get().getAsFile()));
        PluginMetadataSource.requireJunit(
                manifestFile,
                getModulePath().get(),
                plugins,
                getUnitTestDependencies().get());
        PluginMetadataSource.sources(getPackageName().get(), plugins)
                .forEach((name, source) -> write(out, name, source));
    }

    static List<PluginCrate> readPluginList(File list) {
        try {
            return Files.readAllLines(list.toPath(), StandardCharsets.UTF_8).stream()
                    .map(line -> PluginCrate.fromListLine(list, line))
                    .toList();
        } catch (IOException e) {
            throw new GradleException(FailureMessage.of(list, "pluginList", "cannot be read"), e);
        }
    }

    private static void write(File folder, String name, String source) {
        TaskFiles.write(new File(folder, name + ".kt"), "outputDir", source);
    }

    /**
     * Registers the task for a variant that has unit tests, after {@code checkPluginList}, and
     * adds its folder to the unit tests' Kotlin sources. AGP 9.5.1 builds unit tests for the debug
     * variant only; a variant without them gets no task.
     *
     * @param project the app module
     * @param extension the plugin's extension, for the manifest
     * @param pluginList the module's {@code checkPluginList}
     * @param variant the variant
     */
    static void register(
            Project project,
            FramebindAppExtension extension,
            TaskProvider<CheckPluginListTask> pluginList,
            ApplicationVariant variant) {
        UnitTest unitTest = variant.getUnitTest();
        if (unitTest == null) {
            return;
        }
        SourceDirectories.Flat kotlin = unitTest.getSources().getKotlin();
        if (kotlin == null) {
            // No test reaches this: the API declares the value nullable, but AGP 9.5.1 gives every
            // unit test Kotlin sources, so no TestKit build can make it null. A later AGP that
            // drops them fails here.
            throw new GradleException(
                    FailureMessage.of(
                            project.getBuildFile(),
                            "android.sourceSets.kotlin",
                            "the variant's unit tests have no Kotlin sources to add the generated"
                                    + " plugin metadata to"));
        }
        // Read when the task's inputs are, so a dependency the app's build file declares after
        // the plugin is applied counts.
        Configuration compileConfiguration = unitTest.getCompileConfiguration();
        TaskProvider<GeneratePluginMetadataTask> generate =
                project.getTasks()
                        .register(
                                NAME_PREFIX + ManifestChecks.capitalized(variant.getName()),
                                GeneratePluginMetadataTask.class,
                                task -> {
                                    task.setGroup("verification");
                                    task.setDescription(
                                            "Writes the plugins' channel, limit and flag from"
                                                    + " their crates' metadata into the unit tests,"
                                                    + " with a test that the Kotlin classes"
                                                    + " match.");
                                    task.getManifest().set(extension.getManifest());
                                    task.getPluginList()
                                            .set(
                                                    pluginList.flatMap(
                                                            CheckPluginListTask::getPluginList));
                                    task.getPackageName().set(variant.getNamespace());
                                    task.getModulePath().set(project.getPath());
                                    task.getUnitTestDependencies()
                                            .set(
                                                    project.provider(
                                                            () ->
                                                                    declaredModules(
                                                                            compileConfiguration)));
                                });
        kotlin.addGeneratedSourceDirectory(generate, GeneratePluginMetadataTask::getOutputDir);
    }

    /**
     * The {@code group:name} of each module the configuration declares, itself or through a
     * configuration it extends, sorted. Declarations only: resolving the unit tests' classpath
     * here would select artifacts for the project itself, which AGP does with views of its own,
     * and would need the network for a dependency's metadata.
     */
    private static List<String> declaredModules(Configuration configuration) {
        return configuration.getAllDependencies().stream()
                .filter(dependency -> dependency.getGroup() != null)
                .map(dependency -> dependency.getGroup() + ":" + dependency.getName())
                .distinct()
                .sorted()
                .collect(Collectors.toList());
    }
}
