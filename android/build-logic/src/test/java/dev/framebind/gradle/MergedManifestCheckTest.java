package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

public class MergedManifestCheckTest {
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void aComponentALibraryExportsFailsAPackagingBuild() throws IOException {
        fixture.addLibrary(EXPORTED_RECEIVER);
        // This task needs the merged manifest.
        String output = fixture.runner(
                ":app:processDebugManifestForPackage").buildAndFail().getOutput();
        File mergedFolder = new File(fixture.app, "build/intermediates/merged_manifest/debug");
        assertTrue(output, output.contains(
                "framebind-app: " + mergedFolder.getPath() + File.separator));
        assertTrue(
                output,
                output.contains(
                        "/AndroidManifest.xml:"
                                + " receiver[dev.framebind.example.lib.Open].android:exported: must"
                                + " be"
                                + " \"false\": only the launcher activity is exported; the merge"
                                + " report in "
                                + logs().getPath()
                                + " names the manifest that declared it"));
        // The Android plugin has written the report before the check runs.
        assertTrue(new File(logs(), "manifest-merger-debug-report.txt").isFile());
    }

    @Test
    public void aLauncherOnlyALibraryDeclaresIsRefused() throws IOException {
        // The library brings the only launcher.
        fixture.writeAndroidManifest(
                "app",
                "    <application android:allowBackup=\"false\"\n"
                        + "        android:dataExtractionRules="
                        + "\"@xml/data_extraction_rules\" />\n");
        fixture.addLibrary(
                "    <application>\n"
                        + "        <activity android:name=\"dev.framebind.example.lib.Launcher\""
                        + " android:exported=\"true\" android:hardwareAccelerated=\"false\""
                        + " android:configChanges=\"orientation|screenSize|smallestScreenSize|scree"
                        + "nLayout\">\n"
                        + "            <intent-filter>\n"
                        + "                <action android:name=\"android.intent.action.MAIN\" />\n"
                        + "                <category"
                        + " android:name=\"android.intent.category.LAUNCHER\" />\n"
                        + "            </intent-filter>\n"
                        + "        </activity>\n"
                        + "    </application>\n");
        BuildResult result = fixture.runner(":app:processDebugManifestForPackage").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                ": activity: the app module's own manifests declare no launcher"
                                        + " activity; declare it"
                                        + " in the app module, not in a library"));
        assertNull(result.task(":app:processDebugManifestForPackage"));
    }

    @Test
    public void aFailingManifestFailsTheReleaseCheck() throws IOException {
        fixture.addLibrary(EXPORTED_RECEIVER);
        String output = fixture.runner(
                ":app:checkMergedManifestRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(
                "receiver[dev.framebind.example.lib.Open].android:exported: must be"));
    }

    @Test
    public void aReleaseBuildWithoutMemtagModeFailsAndDebugPasses() throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "android:memtagMode=\"async\"", ""));
        BuildResult debug = fixture.runner(":app:checkMergedManifestDebug").build();
        assertEquals(TaskOutcome.SUCCESS, debug.task(":app:checkMergedManifestDebug").getOutcome());
        BuildResult release = fixture.runner(":app:checkMergedManifestRelease").buildAndFail();
        assertTrue(
                release.getOutput(),
                release.getOutput().contains(
                        "application.android:memtagMode: is missing; a release build names its"
                                + " memory tagging mode: off, default, async or sync (off is"
                                + " allowed, forgetting it is not)"));
        assertEquals(TaskOutcome.FAILED, release.task(
                ":app:checkMergedManifestRelease").getOutcome());
    }

    @Test
    public void aBuildTypePlaceholderPutsSyncInDebugAndAsyncInRelease() throws IOException {
        // One placeholder, with a value for each build type.
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "android:memtagMode=\"async\"", "android:memtagMode=\"${framebindMemtag}\""));
        fixture.writeAppBuildFile(
                "buildTypes {\n"
                        + "    getByName(\"debug\") {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"sync\" }\n"
                        + "    getByName(\"release\") {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"async\" }\n"
                        + "}\n",
                "");
        fixture.runner(":app:checkMergedManifestDebug", ":app:checkMergedManifestRelease",
                ":app:checkFinalManifestDebug", ":app:checkFinalManifestRelease").build();
        assertTrue(mergedManifestText("debug"), mergedManifestText("debug").contains(
                "android:memtagMode=\"sync\""));
        assertTrue(mergedManifestText("release"), mergedManifestText("release").contains(
                "android:memtagMode=\"async\""));
    }

    @Test
    public void aThirdBuildTypeNeedsItsOwnPlaceholderValueOrADefaultConfigOne()
            throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "android:memtagMode=\"async\"", "android:memtagMode=\"${framebindMemtag}\""));
        String staging = "    buildTypes { create(\"staging\") {"
                + " initWith(getByName(\"release\")) } }\n";
        fixture.writeAppBuildFile(
                staging + "    buildTypes {\n"
                        + "        getByName(\"debug\") {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"sync\" }\n"
                        + "        getByName(\"release\") {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"async\" }\n"
                        + "    }\n",
                "");
        String output = fixture.runner(":app:checkMergedManifestStaging").buildAndFail()
                .getOutput();
        assertTrue(output, output.contains("Manifest merger failed"));
        assertTrue(output, output.contains("framebindMemtag"));
        // A placeholder in defaultConfig covers every build type.
        fixture.writeAppBuildFile(
                staging + "    defaultConfig {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"async\" }\n"
                        + "    buildTypes { getByName(\"debug\") {"
                        + " manifestPlaceholders[\"framebindMemtag\"] = \"sync\" } }\n",
                "");
        BuildResult result = fixture.runner(":app:checkMergedManifestStaging").build();
        assertEquals(TaskOutcome.SUCCESS,
                result.task(":app:checkMergedManifestStaging").getOutcome());
    }

    @Test
    public void aLibraryCannotSupplyTheMemtagModeTheAppMustChoose() throws IOException {
        // The merger copies a library's memtagMode in when the app has none, so the merged manifest
        // looks fine.
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "android:memtagMode=\"async\"", ""));
        fixture.addLibrary("    <application android:memtagMode=\"off\" />\n");
        BuildResult debug = fixture.runner(":app:checkMergedManifestDebug").build();
        assertEquals(TaskOutcome.SUCCESS, debug.task(":app:checkMergedManifestDebug").getOutcome());
        BuildResult release = fixture.runner(":app:checkMergedManifestRelease").buildAndFail();
        String line = "framebind-app: " + new File(fixture.app, "src/main/AndroidManifest.xml")
                + ": application.android:memtagMode: ";
        assertTrue(release.getOutput(), release.getOutput().contains(line
                + "is not set in the app module's own manifests"));
        String finalOutput = fixture.runner(":app:checkFinalManifestRelease").buildAndFail()
                .getOutput();
        assertTrue(finalOutput, finalOutput.contains(line));
    }

    @Test
    public void aBuildTypeOverlayThatSetsTheMemtagModeMeetsTheRule() throws IOException {
        // The variant's overlays count as the app's own manifests.
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "android:memtagMode=\"async\"", ""));
        fixture.write("app/src/release/AndroidManifest.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                        + "    <application android:memtagMode=\"async\" />\n</manifest>\n");
        BuildResult release = fixture.runner(":app:checkMergedManifestRelease").build();
        assertEquals(TaskOutcome.SUCCESS,
                release.task(":app:checkMergedManifestRelease").getOutcome());
    }

    @Test
    public void aLibrarysProcessesAreNotMergedIntoTheApp() throws IOException {
        // The Android plugin drops a library's <processes>. If a later version merges them, this
        // fails and the rule for processes needs another look.
        fixture.addLibrary(
                "    <application>\n"
                        + "        <processes>\n"
                        + "            <process android:process=\":worker\""
                        + " android:memtagMode=\"off\" />\n"
                        + "        </processes>\n"
                        + "    </application>\n");
        BuildResult release = fixture.runner(":app:checkMergedManifestRelease").build();
        assertEquals(TaskOutcome.SUCCESS,
                release.task(":app:checkMergedManifestRelease").getOutcome());
        String merged = mergedManifestText("release");
        assertTrue(merged, merged.contains("android:memtagMode=\"async\""));
        assertTrue(merged, !merged.contains("<process"));
    }

    @Test
    public void aProcessWithLessTaggingThanTheApplicationFailsTheReleaseBuild()
            throws IOException {
        // Only the app itself can declare a process.
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION.replace(
                "    </application>",
                "        <processes>\n"
                        + "            <process android:process=\":worker\""
                        + " android:memtagMode=\"off\" />\n"
                        + "        </processes>\n"
                        + "    </application>"));
        String output = fixture.runner(
                ":app:checkMergedManifestRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(
                "process.android:memtagMode: must not be weaker than the application's"
                        + " memtagMode"));
        assertTrue(output, output.contains("the merge report in " + logs().getPath()));
    }

    private String mergedManifestText(String variant) throws IOException {
        File merged = new File(fixture.app, "build/intermediates/merged_manifest/" + variant
                + "/process" + Character.toUpperCase(variant.charAt(0)) + variant.substring(1)
                + "MainManifest/AndroidManifest.xml");
        assertTrue(merged.getPath(), merged.isFile());
        return Files.readString(merged.toPath());
    }

    @Test
    public void aLaterTransformThatExportsAReceiverFailsBeforeThePackagingManifest()
            throws IOException {
        // The build file's transform runs after the plugin's, so only the final check sees it.
        fixture.writeAppBuildFile("", LATER_TRANSFORM);
        BuildResult result = fixture.runner(":app:processDebugManifestForPackage").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                "receiver[dev.framebind.example.Later].android:exported: must be"
                                        + " \"false\""));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkFinalManifestDebug").getOutcome());
        assertNull(result.task(":app:processDebugManifestForPackage"));
    }

    @Test
    public void theTestApksDefaultManifestPasses() throws IOException {
        BuildResult result = fixture.runner(":app:processDebugAndroidTestManifest").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(
                ":app:checkTestApkManifestDebug").getOutcome());
    }

    @Test
    public void anExportedComponentInTheTestApkFailsBeforeItsManifestIsProcessed()
            throws IOException {
        // The AndroidTest APK has its own manifest.
        writeTestApkManifest(EXPORTED_RECEIVER);
        BuildResult result = fixture.runner(":app:processDebugAndroidTestManifest").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput().contains(
                        "receiver[dev.framebind.example.lib.Open].android:exported: must be"));
        assertEquals(TaskOutcome.FAILED, result.task(
                ":app:checkTestApkManifestDebug").getOutcome());
        assertNull(result.task(":app:processDebugAndroidTestManifest"));
    }

    @Test
    public void anUnlistedPermissionInTheTestApkFails() throws IOException {
        writeTestApkManifest(
                "    <uses-permission android:name=\"android.permission.CAMERA\" />\n");
        String output = fixture.runner(":app:checkTestApkManifestDebug").buildAndFail().getOutput();
        assertTrue(output, output.contains(
                ": permission.android.permission.CAMERA: requested by the merged manifest"));
    }

    @Test
    public void anExportedComponentOfATestLibraryFailsTheTestApkCheck() throws IOException {
        // What a test library declares ends up in the test APK's manifest.
        fixture.addLibrary(EXPORTED_RECEIVER, "androidTestImplementation");
        BuildResult result = fixture.runner(":app:checkTestApkManifestDebug").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput().contains(
                        "receiver[dev.framebind.example.lib.Open].android:exported: must be"));
        assertEquals(TaskOutcome.FAILED, result.task(
                ":app:checkTestApkManifestDebug").getOutcome());
    }

    @Test
    public void aPermissionOfATestLibraryFailsTheTestApkCheck() throws IOException {
        fixture.addLibrary(
                "    <uses-permission android:name=\"android.permission.CAMERA\" />\n",
                "androidTestImplementation");
        BuildResult result = fixture.runner(":app:checkTestApkManifestDebug").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput().contains(
                        ": permission.android.permission.CAMERA: requested by the merged"
                                + " manifest"));
    }

    @Test
    public void aLauncherOnlyAVariantOverlayDeclaresIsThatVariantsOwn() throws IOException {
        // src/debug/AndroidManifest.xml belongs to the debug variant only, so the release variant
        // has no launcher.
        fixture.writeAndroidManifest(
                "app",
                "    <application android:allowBackup=\"false\"\n"
                        + "        android:dataExtractionRules="
                        + "\"@xml/data_extraction_rules\" />\n");
        writeDebugOverlay(".MainActivity");
        BuildResult debug = fixture.runner(":app:checkMergedManifestDebug").build();
        assertEquals(TaskOutcome.SUCCESS, debug.task(":app:checkMergedManifestDebug").getOutcome());
        String release =
                fixture.runner(":app:checkMergedManifestRelease").buildAndFail().getOutput();
        assertTrue(release, release.contains(
                ": activity: the app module's own manifests declare no launcher activity"));
    }

    @Test
    public void aVariantOverlayLauncherNamedByAPlaceholderIsRefusedNamingTheCause()
            throws IOException {
        fixture.writeAndroidManifest(
                "app",
                "    <application android:allowBackup=\"false\"\n"
                        + "        android:dataExtractionRules="
                        + "\"@xml/data_extraction_rules\" />\n");
        writeDebugOverlay("${applicationId}.MainActivity");
        String output = fixture.runner(":app:checkMergedManifestDebug").buildAndFail().getOutput();
        assertTrue(
                output,
                output.contains(
                        "activity[${applicationId}.MainActivity].android:name: holds a manifest"
                                + " placeholder, which the plugin does not resolve; write the"
                                + " launcher's full class name"));
    }

    private void writeDebugOverlay(String launcherName) throws IOException {
        fixture.write(
                "app/src/debug/AndroidManifest.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                        + "    <application>\n"
                        + "        <activity android:name=\"" + launcherName + "\""
                        + " android:exported=\"true\" android:hardwareAccelerated=\"false\""
                        + " android:configChanges=\"orientation|screenSize|smallestScreenSize|scree"
                        + "nLayout\">\n"
                        + "            <intent-filter>\n"
                        + "                <action android:name=\"android.intent.action.MAIN\" />\n"
                        + "                <category"
                        + " android:name=\"android.intent.category.LAUNCHER\" />\n"
                        + "            </intent-filter>\n"
                        + "        </activity>\n"
                        + "    </application>\n"
                        + "</manifest>\n");
    }

    @Test
    public void theTestApksDefaultManifestHoldsExtractNativeLibsFalse() throws IOException {
        // The Android plugin sets the attribute itself here.
        fixture.runner(":app:processDebugAndroidTestManifest").build();
        File merged =
                new File(
                        fixture.app,
                        "build/intermediates/merged_manifest/debugAndroidTest/"
                                + "mergeDebugAndroidTestManifest/AndroidManifest.xml");
        assertTrue(merged.getPath(), merged.isFile());
        assertTrue(
                Files.readString(merged.toPath()).contains("android:extractNativeLibs=\"false\""));
    }

    @Test
    public void legacyPackagingFailsTheTestApkCheck() throws IOException {
        fixture.writeAppBuildFile("packaging { jniLibs { useLegacyPackaging = true } }\n", "");
        String output =
                fixture.runner(":app:checkTestApkManifestDebug").buildAndFail().getOutput();
        assertTrue(output, output.contains(
                "application.android:extractNativeLibs: must be \"false\""));
    }

    private void writeTestApkManifest(String body) throws IOException {
        fixture.write(
                "app/src/androidTest/AndroidManifest.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                        + body
                        + "</manifest>\n");
    }

    @Test
    public void legacyPackagingFailsTheCheck() throws IOException {
        // Legacy packaging sets extractNativeLibs="true".
        fixture.writeAppBuildFile("packaging { jniLibs { useLegacyPackaging = true } }\n", "");
        String output = fixture.runner(":app:checkMergedManifestDebug").buildAndFail().getOutput();
        assertTrue(output, output.contains(
                "application.android:extractNativeLibs: must be \"false\""));
    }

    @Test
    public void theConfigurationCacheIsReused() throws IOException {
        String[] tasks = {
            "--configuration-cache",
            ":app:checkMergedManifestDebug",
            ":app:checkFinalManifestDebug",
            ":app:processDebugManifestForPackage",
            ":app:checkTestApkManifestDebug"
        };
        fixture.runner(tasks).build();
        BuildResult second = fixture.runner(tasks).build();
        assertTrue(second.getOutput(), second.getOutput().contains(
                "Configuration cache entry reused."));
        assertNotNull(second.task(":app:checkMergedManifestDebug"));
        assertNotNull(second.task(":app:checkFinalManifestDebug"));
        assertNotNull(second.task(":app:processDebugManifestForPackage"));
        assertNotNull(second.task(":app:checkTestApkManifestDebug"));
    }

    private File logs() {
        return new File(fixture.app, "build/outputs/logs");
    }

    private static final String EXPORTED_RECEIVER =
            "    <application>\n"
                    + "        <receiver android:name=\"dev.framebind.example.lib.Open\""
                    + " android:exported=\"true\" />\n"
                    + "    </application>\n";

    /** Runs after the plugin's own transforms. */
    private static final String LATER_TRANSFORM =
            String.join(
                    "\n",
                    "abstract class AddReceiver : DefaultTask() {",
                    "    @get:InputFile abstract val input: RegularFileProperty",
                    "    @get:OutputFile abstract val output: RegularFileProperty",
                    "    @TaskAction fun run() {",
                    "       "
                            + " output.get().asFile.writeText(input.get().asFile.readText().replace"
                            + "(\"</application>\",",
                    "            \"<receiver android:name=\\\"dev.framebind.example.Later\\\""
                            + " android:exported=\\\"true\\\" />\"",
                    "                + \"</application>\"))",
                    "    }",
                    "}",
                    "androidComponents { onVariants { v ->",
                    "    val t = tasks.register(\"addReceiver\" + v.name, AddReceiver::class.java)",
                    "    v.artifacts.use(t)"
                            + ".wiredWithFiles(AddReceiver::input, AddReceiver::output)",
                    "       "
                            + " .toTransform(com.android.build.api.artifact.SingleArtifact.MERGED_M"
                            + "ANIFEST)",
                    "} }",
                    "");

    @Test
    public void theAppsOwnManifestPassesInEveryVariant() throws IOException {
        BuildResult result =
                fixture.runner(":app:checkMergedManifestDebug",
                        ":app:checkMergedManifestRelease").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(
                ":app:checkMergedManifestDebug").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, result.task(
                ":app:checkMergedManifestRelease").getOutcome());
    }
}
