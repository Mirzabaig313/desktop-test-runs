package dev.framebind.gradle;

import org.gradle.api.file.RegularFileProperty;

/**
 * The {@code framebindApp {}} block of an app module. The plugin reads it once the module's
 * build file has run.
 */
public abstract class FramebindAppExtension {
    /** Creates the extension; Gradle instantiates it. */
    public FramebindAppExtension() {}

    /**
     * The app's manifest. The default is {@code framebind-app.properties} in the module's folder.
     *
     * @return the manifest's file
     */
    public abstract RegularFileProperty getManifest();
}
