package dev.framebind.gradle;

import static org.junit.Assert.assertTrue;

import java.io.IOException;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** The settings every app shares: processor types and screenshots ({@link AndroidSettings}). */
public class AndroidSettingsTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void screenshotsAddTheVersionSuffixAndTheBuildConfigFlag() {
        String allowed =
                fixture.runner(
                                "printSettingsDebug",
                                "printSettingsRelease",
                                "-Pframebind.allowScreenshots=true")
                        .build()
                        .getOutput();
        assertTrue(allowed, allowed.contains("debug.versionName=0.1.0-screenshots\n"));
        assertTrue(allowed, allowed.contains("release.versionName=0.1.0-screenshots\n"));
        assertTrue(allowed, allowed.contains("debug.ALLOW_SCREENSHOTS=true\n"));
        String blocked = fixture.runner("printSettingsDebug").build().getOutput();
        assertTrue(blocked, blocked.contains("debug.versionName=0.1.0\n"));
        assertTrue(blocked, blocked.contains("debug.ALLOW_SCREENSHOTS=false\n"));
    }

    @Test
    public void abisDefaultToArm64() {
        assertAbis("[arm64-v8a]");
    }

    @Test
    public void abisComeFromTheProperty() {
        assertAbis("[x86_64]", "-Pframebind.abis=x86_64");
        assertAbis("[arm64-v8a, x86_64]", "-Pframebind.abis=arm64-v8a, x86_64");
    }

    @Test
    public void abisOutsideTheTwoProcessorTypesFail() {
        assertAbisRefused("-Pframebind.abis=mips");
    }

    @Test
    public void emptyAbisFail() {
        assertAbisRefused("-Pframebind.abis=");
    }

    @Test
    public void controlCharacterInAbisIsNotEchoed() {
        String output = assertAbisRefused("-Pframebind.abis=x86\nINJECTED");
        assertTrue(output, !output.contains("INJECTED"));
    }

    @Test
    public void moduleAbiFiltersWiderThanThePropertyFail() throws IOException {
        fixture.writeAppBuildFile("defaultConfig { ndk { abiFilters += \"x86\" } }\n", "");
        assertModuleSettingRefused("android.defaultConfig.ndk.abiFilters");
    }

    @Test
    public void flavorAbiFiltersFail() throws IOException {
        fixture.writeAppBuildFile(
                "flavorDimensions += \"tier\"\n"
                        + "productFlavors { create(\"paid\") { dimension = \"tier\";"
                        + " ndk { abiFilters += \"x86_64\" } } }\n",
                "");
        assertModuleSettingRefused("android.productFlavors.paid.ndk.abiFilters");
    }

    @Test
    public void buildTypeAbiFiltersFail() throws IOException {
        fixture.writeAppBuildFile(
                "buildTypes { getByName(\"debug\") { ndk { abiFilters += \"x86_64\" } } }\n", "");
        assertModuleSettingRefused("android.buildTypes.debug.ndk.abiFilters");
    }

    @Test
    public void abiFiltersWidenedByALaterFinalizeDslCallbackFail() throws IOException {
        // The build file's own finalizeDsl runs after the plugin's; the check reads the final DSL.
        fixture.writeAppBuildFile(
                "",
                "androidComponents { finalizeDsl { it.defaultConfig.ndk.abiFilters += \"x86\" }"
                        + " }\n");
        assertModuleSettingRefused("android.defaultConfig.ndk.abiFilters");
    }

    @Test
    public void abiSplitsFail() throws IOException {
        fixture.writeAppBuildFile("splits { abi { isEnable = true } }\n", "");
        assertModuleSettingRefused("android.splits.abi");
    }

    private void assertAbis(String expected, String... arguments) {
        String[] all = new String[arguments.length + 1];
        all[0] = "printAbis";
        System.arraycopy(arguments, 0, all, 1, arguments.length);
        String output = fixture.runner(all).build().getOutput();
        assertTrue(output, output.contains("abis=" + expected + "\n"));
    }

    private String assertAbisRefused(String argument) {
        String output = fixture.runner("help", argument).buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": framebind.abis: must list arm64-v8a, x86_64 or both,"
                                + " comma-separated"));
        return output;
    }

    private void assertModuleSettingRefused(String key) {
        String output = fixture.runner("help").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + fixture.buildFile().getPath()
                                + ": "
                                + key
                                + ": the processor types come from -Pframebind.abis; remove this"
                                + " setting"));
    }
}
