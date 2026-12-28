package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.api.tasks.UntrackedTask;

/**
 * {@code checkPluginList}: compares the plugin crates among the app crate's normal dependencies
 * with the {@code plugin.*} entries of the app's manifest, and writes them to {@code
 * build/framebind/plugins.txt}.
 */
@UntrackedTask(
        because =
                "cargo metadata reads every Cargo.toml the workspace reaches, path dependencies"
                        + " outside it included; one missed input would hide a plugin crate, so it"
                        + " runs every build")
public abstract class CheckPluginListTask extends DefaultTask
        implements FailureOutput.Keeper {
    /** The task's name. */
    public static final String NAME = "checkPluginList";

    /** Called by Gradle. */
    public CheckPluginListTask() {}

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

    /**
     * {@return the sorted list of plugin crates with their metadata, written when the check passes}
     */
    @OutputFile
    public abstract RegularFileProperty getPluginList();

    /** Compares the crates and writes the list. */
    @TaskAction
    public void check() {
        File list = getPluginList().get().getAsFile();
        // So that a failing run leaves no list.
        TaskFiles.delete(list, "pluginList");
        FailureOutput failures = clearFailureOutput();
        File file = getManifest().get().getAsFile();
        AppManifest manifest = AppManifest.read(file);
        File cargo = Executables.cargo(file);
        String json =
                CargoRun.metadata(
                        file,
                        cargo,
                        manifest.getRustWorkspace(),
                        CargoRun.LIMITS,
                        failures);
        CargoMetadata.Tree tree =
                CargoMetadata.parse(file, json).walk(file, manifest.getRustCrate());
        List<String> problems =
                listProblems(file, manifest.getPluginCrates(), tree);
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
        StringBuilder text = new StringBuilder();
        tree.plugins().values().forEach(plugin -> text.append(plugin.listLine()).append('\n'));
        TaskFiles.write(list, "pluginList", text.toString());
    }

    /**
     * One message for each plugin crate without an entry and each entry without a plugin crate.
     *
     * @param manifest the app's manifest, named in each message
     * @param entries the crates of the {@code plugin.*} entries
     * @param tree the packages that the app's crate depends on
     */
    static List<String> listProblems(
            File manifest, Set<String> entries, CargoMetadata.Tree tree) {
        List<String> problems = new ArrayList<>();
        for (String crate : tree.plugins().keySet()) {
            if (!entries.contains(crate)) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                AppManifest.PLUGIN_PREFIX + crate,
                                "is a plugin crate in the dependencies of the crate "
                                        + AppManifest.RUST_CRATE
                                        + " names; add this key's .module and .class entries"));
            }
        }
        for (String crate : entries) {
            if (!tree.packageNames().contains(crate)) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                AppManifest.PLUGIN_PREFIX + crate,
                                "no crate of this name is in the normal dependencies of the"
                                        + " crate "
                                        + AppManifest.RUST_CRATE
                                        + " names; remove the entry or add the dependency"));
            } else if (!tree.plugins().containsKey(crate)) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                AppManifest.PLUGIN_PREFIX + crate,
                                "is in the dependencies of the crate "
                                        + AppManifest.RUST_CRATE
                                        + " names, but its Cargo.toml has no"
                                        + " [package.metadata.framebind] kind = \"plugin\""));
            }
        }
        return problems;
    }
}
