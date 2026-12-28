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
 * What a check needs to know of the app module's own manifests, to tell the app's launcher and
 * memory tagging mode from those of a library.
 */
public interface AppLauncherInputs {
    /** {@return the app module's own manifests, present or not} */
    @InputFiles
    @PathSensitive(PathSensitivity.ABSOLUTE)
    ConfigurableFileCollection getSourceManifests();

    /** {@return the module's namespace, which completes a short activity name} */
    @Input
    Property<String> getNamespace();

    /** {@return the app module's own manifests as a list} */
    default List<File> appManifests() {
        return new ArrayList<>(getSourceManifests().getFiles());
    }

    /** {@return the full class names of the launchers that the app module declares} */
    default Set<String> appLaunchers() {
        return MergedManifestRules.declaredLaunchers(appManifests(), getNamespace().get());
    }
}
