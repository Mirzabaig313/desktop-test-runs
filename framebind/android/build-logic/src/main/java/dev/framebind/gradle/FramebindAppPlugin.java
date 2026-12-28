package dev.framebind.gradle;

import com.android.build.api.dsl.ApplicationExtension;
import com.android.build.api.variant.ApplicationAndroidComponentsExtension;
import com.android.build.api.variant.ApplicationVariant;
import java.io.File;
import java.nio.file.Files;
import java.util.List;
import org.gradle.api.Action;
import org.gradle.api.GradleException;
import org.gradle.api.Plugin;
import org.gradle.api.Project;
import org.gradle.api.provider.Provider;

/**
 * The Gradle plugin {@code dev.framebind.app} for the app module of a Framebind app.
 *
 * <p>It applies {@code com.android.application} itself, reads the app's {@link AppManifest
 * manifest}, builds the Rust library for each variant and packages it. Before anything is packaged
 * it checks the merged manifest ({@link ManifestChecks}), the network rules ({@link
 * CheckNetworkConfigTask}) and the native libraries ({@link RustLibraryTasks}). The AndroidTest APK
 * gets checks of its own. Unit tests get a generated check of the plugins ({@link
 * GeneratePluginMetadataTask}).
 *
 * <p>Dynamic features, CMake and ndk-build are refused, since no check covers them.
 */
public final class FramebindAppPlugin implements Plugin<Project> {
    /**
     * The NDK that builds the Rust library and strips the packaged ones. Without it the Android
     * plugin strips with an NDK of its own choice.
     */
    public static final String NDK_VERSION = "30.0.16248370";

    /** The task that checks the app's manifest. */
    public static final String CHECK_APP_MANIFEST = "checkAppManifest";

    /** Called by Gradle. */
    public FramebindAppPlugin() {}

    /**
     * Sets the module up.
     *
     * @param project the app module
     */
    @Override
    public void apply(Project project) {
        project.getPluginManager().apply("com.android.application");
        ApplicationExtension android =
                project.getExtensions().getByType(ApplicationExtension.class);
        android.setNdkVersion(NDK_VERSION);
        List<String> abis = AndroidSettings.apply(project, android);
        RustLibraryTasks.clearSourceSetJniLibs(android);

        FramebindAppExtension extension =
                project.getExtensions().create("framebindApp", FramebindAppExtension.class);
        extension
                .getManifest()
                .convention(project.getLayout().getProjectDirectory().file(AppManifest.FILE_NAME));
        // Read through a provider, so that the configuration cache notices a change. As bytes,
        // since AppManifest decodes them as UTF-8 whatever the JVM's default is.
        Provider<byte[]> manifestBytes =
                project.getProviders().fileContents(extension.getManifest()).getAsBytes();
        Provider<List<File>> filesChecked =
                extension
                        .getManifest()
                        .zip(
                                manifestBytes,
                                (file, bytes) -> AppManifest.parse(file.getAsFile(), bytes))
                        .map(AppManifest::getFilesChecked);
        ManifestChecks checks = new ManifestChecks(project, extension, filesChecked);
        // For running by hand. Every build goes through the variant checks.
        checks.registerManifestCheck();

        File buildFile = project.getBuildFile();
        ApplicationAndroidComponentsExtension components =
                project.getExtensions().getByType(ApplicationAndroidComponentsExtension.class);
        RustLibraryTasks rustLibrary =
                new RustLibraryTasks(
                        project,
                        extension,
                        checks.pluginList(),
                        abis,
                        components.getSdkComponents().getNdkDirectory());
        // The casts pick the Action overloads. The others take Kotlin function types.
        components.finalizeDsl(
                (Action<ApplicationExtension>)
                        dsl -> {
                            checkModuleSettings(buildFile, dsl, abis);
                            applyManifest(dsl, buildFile, extension, manifestBytes);
                        });
        // Checked twice. The first time comes before the Android plugin's own validation, which has
        // a less helpful message for ABI splits. The second time comes after every finalizeDsl
        // callback of the build file, which can still change the settings.
        components.onVariants(
                components.selector().all(),
                (Action<ApplicationVariant>)
                        variant -> {
                            checkModuleSettings(buildFile, android, abis);
                            checks.registerVariantCheck(variant);
                            checks.registerPermissionCheck(variant);
                            checks.registerMergedManifestCheck(variant);
                            checks.registerFinalManifestCheck(variant);
                            checks.registerTestApkManifestCheck(variant);
                            checks.registerNetworkConfigCheck(variant);
                            rustLibrary.register(variant);
                            GeneratePluginMetadataTask.register(
                                    project, extension, checks.pluginList(), variant);
                        });
    }

    private static void checkModuleSettings(
            File buildFile, ApplicationExtension dsl, List<String> abis) {
        NdkVersionCheck.check(buildFile, dsl.getNdkVersion());
        AndroidSettings.checkModuleKeepsTheAbis(buildFile, dsl, abis);
        if (!dsl.getDynamicFeatures().isEmpty()) {
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            "android.dynamicFeatures",
                            "dynamic-feature modules are not supported: no check of the plugin"
                                    + " covers them; remove this setting"));
        }
        refuseExternalNativeBuild(buildFile, dsl);
    }

    private static void refuseExternalNativeBuild(File buildFile, ApplicationExtension dsl) {
        if (dsl.getExternalNativeBuild().getCmake().getPath() != null
                || dsl.getExternalNativeBuild().getNdkBuild().getPath() != null) {
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            "android.externalNativeBuild",
                            "CMake and ndk-build are not supported: the app's native code is its"
                                    + " Rust crate, which the plugin builds; remove this setting"));
        }
    }

    /**
     * Sets the application id from the manifest. A module that sets its own is refused, or the
     * plugin would silently replace it. A later change, such as a suffix or a flavour, is refused
     * by the variant check.
     */
    private static void applyManifest(
            ApplicationExtension dsl,
            File buildFile,
            FramebindAppExtension extension,
            Provider<byte[]> manifestBytes) {
        File file = extension.getManifest().get().getAsFile();
        // Gradle's own error for an unreadable file names no key.
        if (!file.isFile()) {
            throw AppManifest.missingFile(file);
        }
        if (!Files.isReadable(file.toPath())) {
            throw AppManifest.unreadableFile(file, null);
        }
        byte[] bytes = manifestBytes.getOrNull();
        // Only when the file was deleted since the check above.
        if (bytes == null) {
            throw AppManifest.missingFile(file);
        }
        AppManifest manifest = AppManifest.parse(file, bytes);
        if (dsl.getDefaultConfig().getApplicationId() != null) {
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            "android.defaultConfig.applicationId",
                            "the application id comes from "
                                    + AppManifest.APPLICATION_ID
                                    + " in the app's manifest; remove this setting"));
        }
        dsl.getDefaultConfig().setApplicationId(manifest.getApplicationId());
        AndroidSettings.applyEnv(dsl, manifest.getEnv());
    }
}
