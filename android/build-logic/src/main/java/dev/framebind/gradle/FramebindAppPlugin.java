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
 * The Gradle plugin {@code dev.framebind.app}, applied by an app module of a Framebind app.
 *
 * <p>It applies {@code com.android.application} itself, so an app module's {@code plugins {}}
 * block holds this one line and the order of plugin lines cannot matter. It sets the NDK version
 * the framework builds with and the settings every app shares ({@link AndroidSettings}), reads
 * the app's manifest ({@code framebindApp { manifest }}) once the module's build file has run,
 * and sets the application id from it. Each variant gets three checks that transform its merged
 * manifest ({@link ManifestChecks}), so every task that uses the merged manifest runs them first,
 * and a fourth that reads the final merged manifest, after every transform, before the AGP tasks
 * that package it. A fifth reads the network security config that final manifest names, from the
 * variant's resources ({@link CheckNetworkConfigTask}), before the same tasks. The
 * {@code AndroidTest} APK's own merged manifest gets a check of its own, before the tasks that
 * process and package it. A module with dynamic features is refused. Each
 * variant's Rust library is built by the plugin and checked for the host's entry point before the
 * variant's jniLibs are merged, and every library the variant packages is checked for 16 KB pages
 * before the packaging tasks ({@link RustLibraryTasks}). CMake and ndk-build are refused. A
 * variant with unit tests also gets {@code generatePluginMetadata<Variant>}, which writes the
 * plugins' Rust-side metadata and a test of the Kotlin halves into those tests
 * ({@link GeneratePluginMetadataTask}).
 */
public final class FramebindAppPlugin implements Plugin<Project> {
    /**
     * The NDK the framework builds with. Without it AGP picks its own default NDK, a different
     * one, to strip the packaged libraries; the Cargo task builds with the NDK of this version.
     * The same version is written in AGENTS.md ("Toolchain") and in the NDK clippy line of the
     * checks.
     */
    public static final String NDK_VERSION = "30.0.16248370";

    /** The task that checks the manifest, one per app module. */
    public static final String CHECK_APP_MANIFEST = "checkAppManifest";

    /** Creates the plugin; Gradle calls it once per module that applies the plugin. */
    public FramebindAppPlugin() {}

    /**
     * Applies {@code com.android.application}, sets the NDK version and the shared settings,
     * registers the extension and the checks, and reads the manifest when AGP finalizes its DSL.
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
        // Read through Gradle's providers, so the configuration cache sees the manifest as input.
        // Bytes, not text: AppManifest decodes them as UTF-8 whatever the JVM's default charset.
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
        // The module's own check is for running by hand; the variant checks guard every path.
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
        // The casts pick the Action overloads; the others take Kotlin function types.
        components.finalizeDsl(
                (Action<ApplicationExtension>)
                        dsl -> {
                            checkModuleSettings(buildFile, dsl, abis);
                            applyManifest(dsl, buildFile, extension, manifestBytes);
                        });
        // The NDK and ABI checks run twice. In finalizeDsl they run before AGP's own validation,
        // which refuses ABI splits beside ABI filters with a message of its own. A finalizeDsl
        // callback the build file registers runs after the plugin's, so they run again here, once
        // every callback has run and the DSL is final.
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
        // No check of the plugin was built or tested for dynamic-feature modules, so an app that
        // names one is refused rather than left half checked.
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

    /**
     * The app's native code is its Rust crate, which the plugin builds and checks; a CMake or
     * ndk-build project in the app module would package libraries no check of the plugin reads.
     */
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
     * Reads the manifest and sets the application id from it. The id has one source: a module
     * that sets {@code defaultConfig.applicationId} itself is refused, since the plugin would
     * otherwise replace it with no message. The DSL's id is null until something sets it, and this
     * runs after the module's build file, so a value here is the module's own. Whatever changes the
     * id later (a suffix, a flavour, a later callback) is refused by the variant check, which
     * compares the final id.
     */
    private static void applyManifest(
            ApplicationExtension dsl,
            File buildFile,
            FramebindAppExtension extension,
            Provider<byte[]> manifestBytes) {
        File file = extension.getManifest().get().getAsFile();
        // Checked first: Gradle's own error for an unreadable file names no key.
        if (!file.isFile()) {
            throw AppManifest.missingFile(file);
        }
        if (!Files.isReadable(file.toPath())) {
            throw AppManifest.unreadableFile(file, null);
        }
        byte[] bytes = manifestBytes.getOrNull();
        // No test reaches this: the file was just found readable, so Gradle reads it; only a
        // file deleted between the two checks gets here.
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
