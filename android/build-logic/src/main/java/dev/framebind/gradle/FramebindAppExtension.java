package dev.framebind.gradle;

import org.gradle.api.file.RegularFileProperty;

/** The {@code framebindApp {}} block of an app module. */
public abstract class FramebindAppExtension {
    /** Called by Gradle. */
    public FramebindAppExtension() {}

    /**
     * {@return the app's manifest} The default is {@code framebind-app.properties} in the module's
     * folder.
     */
    public abstract RegularFileProperty getManifest();
}
