package dev.framebind.gradle;

import com.android.build.api.dsl.ApplicationExtension;
import com.android.build.api.dsl.BuildType;
import com.android.build.api.dsl.ProductFlavor;
import java.io.File;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.gradle.api.GradleException;
import org.gradle.api.Project;

/**
 * The Android settings that every Framebind app shares. The Gradle properties {@code
 * framebind.abis} and {@code framebind.allowScreenshots} change them.
 */
final class AndroidSettings {
    /** The processor types in the APK, separated by commas. */
    static final String ABIS_PROPERTY = "framebind.abis";
    /** {@code true} leaves out {@code FLAG_SECURE}, for test builds. */
    static final String ALLOW_SCREENSHOTS_PROPERTY = "framebind.allowScreenshots";

    /** The field of {@code BuildConfig} that the app's activity reads. */
    static final String ALLOW_SCREENSHOTS_FIELD = "ALLOW_SCREENSHOTS";

    private static final Set<String> BUILT_ABIS = Set.of("arm64-v8a", "x86_64");
    /** Phones only, so that the APK holds no library that its phone cannot run. */
    private static final String DEFAULT_ABI = "arm64-v8a";

    private AndroidSettings() {}

    /**
     * Sets the processor types and {@code BuildConfig.ALLOW_SCREENSHOTS}. A build that allows
     * screenshots gets the version name suffix {@code -screenshots}, so that nobody takes it for a
     * release.
     *
     * @return the processor types
     */
    static List<String> apply(Project project, ApplicationExtension android) {
        List<String> abis =
                packagedAbis(
                        project.getBuildFile(),
                        project.getProviders().gradleProperty(ABIS_PROPERTY).getOrNull());
        android.getDefaultConfig().getNdk().getAbiFilters().addAll(abis);
        boolean allowScreenshots = screenshotsRequested(project);
        android.getDefaultConfig()
                .buildConfigField(
                        "boolean", ALLOW_SCREENSHOTS_FIELD, String.valueOf(allowScreenshots));
        if (allowScreenshots) {
            android.getDefaultConfig().setVersionNameSuffix("-screenshots");
        }
        android.getBuildFeatures().setBuildConfig(true);
        return abis;
    }

    /**
     * Refuses a module that chooses processor types itself. Call it once the settings are final.
     */
    static void checkModuleKeepsTheAbis(
            File buildFile, ApplicationExtension dsl, List<String> abis) {
        if (!dsl.getDefaultConfig().getNdk().getAbiFilters().equals(new HashSet<>(abis))) {
            throw moduleAbiSetting(buildFile, "android.defaultConfig.ndk.abiFilters");
        }
        for (BuildType buildType : dsl.getBuildTypes()) {
            if (!buildType.getNdk().getAbiFilters().isEmpty()) {
                throw moduleAbiSetting(
                        buildFile, "android.buildTypes." + buildType.getName() + ".ndk.abiFilters");
            }
        }
        for (ProductFlavor flavor : dsl.getProductFlavors()) {
            if (!flavor.getNdk().getAbiFilters().isEmpty()) {
                throw moduleAbiSetting(
                        buildFile,
                        "android.productFlavors." + flavor.getName() + ".ndk.abiFilters");
            }
        }
        if (dsl.getSplits().getAbi().isEnable()) {
            throw moduleAbiSetting(buildFile, "android.splits.abi");
        }
    }

    private static GradleException moduleAbiSetting(File buildFile, String key) {
        return new GradleException(
                FailureMessage.of(
                        buildFile,
                        key,
                        "the processor types come from -P"
                                + ABIS_PROPERTY
                                + "; remove this setting"));
    }

    /** Adds each {@code app.env.<NAME>} as a string to {@code BuildConfig}. */
    static void applyEnv(ApplicationExtension android, Map<String, String> env) {
        env.forEach(
                (name, value) ->
                        android.getDefaultConfig()
                                .buildConfigField("String", name, javaStringLiteral(value)));
    }

    /**
     * {@code value} as a Java string literal. The manifest refuses control characters, so only
     * backslashes and quotes need an escape.
     */
    static String javaStringLiteral(String value) {
        return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    static boolean screenshotsRequested(Project project) {
        return "true".equals(
                project.getProviders().gradleProperty(ALLOW_SCREENSHOTS_PROPERTY).getOrNull());
    }

    /** The failure does not repeat the property's value. */
    private static List<String> packagedAbis(File buildFile, String property) {
        List<String> abis = new ArrayList<>();
        for (String abi : (property == null ? DEFAULT_ABI : property).split(",")) {
            if (!abi.trim().isEmpty()) {
                abis.add(abi.trim());
            }
        }
        if (abis.isEmpty() || !BUILT_ABIS.containsAll(abis)) {
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            ABIS_PROPERTY,
                            "must list arm64-v8a, x86_64 or both, comma-separated"));
        }
        return abis;
    }
}
