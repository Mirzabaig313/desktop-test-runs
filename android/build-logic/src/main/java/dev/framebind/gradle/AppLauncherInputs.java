package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;

/**
 * The inputs a check needs to pin the merged manifest's launcher and memory tagging mode to the
 * ones the app module declares itself: the module's own source manifests and its namespace.
 */
public interface AppLauncherInputs {
    /**
     * The app module's own source manifests ({@code Sources.getManifests()}), not its libraries'.
     *
     * @return the files, present or not
     */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    ConfigurableFileCollection getSourceManifests();

    /**
     * The module's namespace, against which a relative activity name resolves.
     *
     * @return the namespace
     */
    @Input
    Property<String> getNamespace();

    /**
     * The app module's own source manifests, as the merged-manifest rules read them.
     *
     * @return the files, present or not
     */
    default List<File> appManifests() {
        return new ArrayList<>(getSourceManifests().getFiles());
    }

    /**
     * The launcher activities the app module declares, read when the task runs.
     *
     * @return the full class names
     */
    default Set<String> appLaunchers() {
        return MergedManifestRules.declaredLaunchers(appManifests(), getNamespace().get());
    }
}
