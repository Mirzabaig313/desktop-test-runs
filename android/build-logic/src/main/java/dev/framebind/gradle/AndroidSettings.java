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
 * The Android settings every Framebind app shares, from two Gradle properties that
 * {@code scripts/build-android.sh} passes: the processor types the APK carries
 * ({@code framebind.abis}) and whether a local test build allows screenshots
 * ({@code framebind.allowScreenshots}).
 */
final class AndroidSettings {
    /** The processor types the APK carries, comma-separated. */
    static final String ABIS_PROPERTY = "framebind.abis";
    /** {@code true} for a local test build that allows screenshots (no {@code FLAG_SECURE}). */
    static final String ALLOW_SCREENSHOTS_PROPERTY = "framebind.allowScreenshots";

    /** The build-config field the app's activity reads to allow screenshots. */
    static final String ALLOW_SCREENSHOTS_FIELD = "ALLOW_SCREENSHOTS";

    private static final Set<String> BUILT_ABIS = Set.of("arm64-v8a", "x86_64");
    /** One processor type by default (phones), so an APK holds no library its phone cannot run. */
    private static final String DEFAULT_ABI = "arm64-v8a";

    private AndroidSettings() {}

    /**
     * Sets the ABI filters, the {@code BuildConfig.ALLOW_SCREENSHOTS} flag and, for a build that
     * allows screenshots, the {@code -screenshots} version-name suffix, so such a build cannot be
     * mistaken for a real one.
     *
     * @param project the app module
     * @param android the module's Android settings
     * @throws GradleException when {@code framebind.abis} names another processor type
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
     * Refuses a module whose own ABI settings change the processor types the property chose:
     * filters of its own in {@code defaultConfig}, a build type or a flavour, or ABI splits. Run
     * once the module's build file has run, as the NDK version check is.
     *
     * @param buildFile the module's build file, named in the failure
     * @param dsl the module's Android settings, final
     * @param abis the processor types {@link #apply} set
     * @throws GradleException naming the setting at fault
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

    /**
     * Adds each {@code app.env.<NAME>} as the {@code BuildConfig} string field {@code <NAME>}.
     *
     * @param android the module's Android settings
     * @param env the manifest's build values, by name
     */
    static void applyEnv(ApplicationExtension android, Map<String, String> env) {
        env.forEach(
                (name, value) ->
                        android.getDefaultConfig()
                                .buildConfigField("String", name, javaStringLiteral(value)));
    }

    /**
     * {@code value} as a Java string literal, quoted, with each backslash and quote escaped. The
     * manifest refuses control characters, so nothing else needs escaping; an escaped backslash
     * keeps a {@code \\u} in the value from being read as a Unicode escape.
     *
     * @param value the value
     * @return the literal
     */
    static String javaStringLiteral(String value) {
        return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    /**
     * Whether {@code -Pframebind.allowScreenshots=true} was passed.
     *
     * @param project the app module
     * @return the setting
     */
    static boolean screenshotsRequested(Project project) {
        return "true".equals(
                project.getProviders().gradleProperty(ALLOW_SCREENSHOTS_PROPERTY).getOrNull());
    }

    /**
     * The processor types from the property's value: {@code arm64-v8a} when absent. The failure
     * does not repeat the value, which comes from the command line.
     */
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
