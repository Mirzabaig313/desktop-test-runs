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
 * {@code generatePluginMetadata<Variant>}: adds a test to the variant's unit tests that compares
 * each plugin's Kotlin class with the metadata of its crate ({@link PluginMetadataSource}).
 */
@DisableCachingByDefault(because = "Its output is two small files; rewriting them is cheap")
public abstract class GeneratePluginMetadataTask extends DefaultTask {
    /** The start of the task's name. */
    public static final String NAME_PREFIX = "generatePluginMetadata";

    /** Called by Gradle. */
    public GeneratePluginMetadataTask() {}

    /**
     * {@return the app's manifest} Failures name its path, so the absolute path is part of the
     * input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /** {@return the list from {@code checkPluginList}} */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getPluginList();

    /** {@return the package of the generated files, which is the module's namespace} */
    @Input
    public abstract Property<String> getPackageName();

    /** {@return the module's Gradle path} The failure about a missing JUnit names it. */
    @Input
    public abstract Property<String> getModulePath();

    /** {@return the {@code group:name} of each dependency that the unit tests declare} */
    @Input
    public abstract ListProperty<String> getUnitTestDependencies();

    /** {@return the folder for the generated Kotlin} */
    @OutputDirectory
    public abstract DirectoryProperty getOutputDir();

    /** Writes the files, or none without plugins. */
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

    /** Registers the task for a variant that has unit tests, by default the debug variant only. */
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
            // The API allows null, but the Android plugin gives every unit test these sources.
            throw new GradleException(
                    FailureMessage.of(
                            project.getBuildFile(),
                            "android.sourceSets.kotlin",
                            "the variant's unit tests have no Kotlin sources to add the generated"
                                    + " plugin metadata to"));
        }
        // Read with the task's inputs, so that a dependency declared later in the build file
        // counts.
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

    /** Only what is declared, without resolving it, which could need the network. */
    private static List<String> declaredModules(Configuration configuration) {
        return configuration.getAllDependencies().stream()
                .filter(dependency -> dependency.getGroup() != null)
                .map(dependency -> dependency.getGroup() + ":" + dependency.getName())
                .distinct()
                .sorted()
                .collect(Collectors.toList());
    }
}
