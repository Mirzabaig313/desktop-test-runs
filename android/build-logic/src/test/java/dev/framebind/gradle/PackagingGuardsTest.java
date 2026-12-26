package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The three guards on what a variant packages: the permission check, the variant's manifest check
 * (the screenshot refusal and the final application id) and the merged-manifest rules. Each
 * transforms the variant's merged manifest, so every task that packages, installs or bundles the
 * variant runs them. The checks of the final manifest, the network security config and the
 * packaged libraries are tied to those tasks by name.
 */
public class PackagingGuardsTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String CAMERA =
            "    <uses-permission android:name=\"android.permission.CAMERA\" />\n";

    /** Every task that makes, installs or extracts an artifact of a variant, by name. */
    private static final List<String> PACKAGING_TASKS =
            List.of(
                    "assemble%s",
                    "package%s",
                    "install%s",
                    "bundle%s",
                    "package%sBundle",
                    "package%sUniversalApk",
                    "extractApksFor%s");

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void everyPackagingTaskRunsEveryGuard() throws IOException {
        for (String variant : List.of("Debug", "Release")) {
            for (String pattern : PACKAGING_TASKS) {
                String task = String.format(pattern, variant);
                String output = fixture.runner("--dry-run", ":app:" + task).build().getOutput();
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkPermissions" + variant + " SKIPPED"));
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkAppManifest" + variant + " SKIPPED"));
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkMergedManifest" + variant + " SKIPPED"));
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkFinalManifest" + variant + " SKIPPED"));
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkPackagedLibraries" + variant + " SKIPPED"));
                assertTrue(task + "\n" + output, output.contains(
                        ":app:checkNetworkConfig" + variant + " SKIPPED"));
            }
        }
    }

    /**
     * Each task the final check is tied to by name has it as a direct dependency. A dry run shows
     * the whole graph, where one consumer reaching another would hide a renamed one; this reads
     * each task's own {@code dependsOn}.
     */
    @Test
    public void eachNamedTaskDependsOnTheFinalCheckDirectly() throws IOException {
        fixture.writeAppBuildFile("", PRINT_EDGES);
        String output = fixture.runner("help").build().getOutput();
        for (String variant : List.of("Debug", "Release")) {
            for (String pattern : FINAL_CHECK_DEPENDENTS) {
                String task = String.format(pattern, variant);
                assertTrue(task + "\n" + output, output.contains("edge " + task + " -> "));
                assertTrue(
                        task + "\n" + output,
                        output.contains(
                                "edge " + task + " -> checkFinalManifest" + variant + "\n"));
                assertTrue(
                        task + "\n" + output,
                        output.contains(
                                "edge " + task + " -> checkNetworkConfig" + variant + "\n"));
            }
        }
    }

    @Test
    public void eachPackagingTaskDependsOnThePackagedLibraryCheckDirectly() throws IOException {
        fixture.writeAppBuildFile("", PRINT_EDGES);
        String output = fixture.runner("help").build().getOutput();
        for (String variant : List.of("Debug", "Release")) {
            for (String task : ManifestChecks.packagingTasks(variant)) {
                assertTrue(
                        task + "\n" + output,
                        output.contains(
                                "edge " + task + " -> checkPackagedLibraries" + variant + "\n"));
            }
        }
    }

    @Test
    public void testApkTasksDependDirectlyOnTheCheck() throws IOException {
        fixture.writeAppBuildFile("", PRINT_EDGES);
        String output = fixture.runner("help").build().getOutput();
        for (String task : List.of("processDebugAndroidTestManifest", "packageDebugAndroidTest")) {
            assertTrue(task + "\n" + output, output.contains("edge " + task + " ->"
                    + " checkTestApkManifestDebug\n"));
        }
        for (String task : List.of("packageDebugAndroidTest", "installDebugAndroidTest")) {
            assertTrue(task + "\n" + output, output.contains("edge " + task + " ->"
                    + " checkTestApkLibrariesDebug\n"));
        }
    }

    @Test
    public void assemblingTheTestApkRunsItsLibraryCheck() throws IOException {
        String output =
                fixture.runner("--dry-run", ":app:assembleDebugAndroidTest").build().getOutput();
        assertTrue(output, output.contains(":app:checkTestApkLibrariesDebug SKIPPED"));
    }

    /**
     * The tasks the final check is tied to by name: the three that read the final merged manifest,
     * and the packaging tasks themselves, so an artifact is still stopped if AGP renames one of
     * the three.
     */
    private static final List<String> FINAL_CHECK_DEPENDENTS =
            List.of(
                    "process%sManifest",
                    "process%sManifestForPackage",
                    "processApplicationManifest%sForBundle",
                    "package%s",
                    "bundle%s",
                    "package%sBundle",
                    "package%sUniversalApk",
                    "install%s");

    /** Prints, for every task of the app, one line per task it names in its own dependsOn. */
    private static final String PRINT_EDGES =
            String.join(
                    "\n",
                    "afterEvaluate {",
                    "    tasks.toList().forEach { task ->",
                    "        println(\"edge \" + task.name + \" -> \")",
                    "        task.dependsOn.forEach { dep ->",
                    "            val name = when (dep) {",
                    "                is TaskProvider<*> -> dep.name",
                    "                is Task -> dep.name",
                    "                else -> dep.toString()",
                    "            }",
                    "            println(\"edge \" + task.name + \" -> \" + name)",
                    "        }",
                    "    }",
                    "}",
                    "");

    @Test
    public void unlistedPermissionFails() throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION + CAMERA);
        String output = fixture.runner(":app:checkPermissionsDebug").buildAndFail().getOutput();
        assertTrue(output, output.contains(unlisted("android.permission.CAMERA")));
    }

    @Test
    public void aRealBuildOfAConsumerFailsOnAnUnlistedPermission() throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION + CAMERA);
        // processDebugManifestForPackage consumes the merged manifest to package it; the guard
        // stops it, not only a dry run's task graph.
        String output = fixture.runner(
                ":app:processDebugManifestForPackage").buildAndFail().getOutput();
        assertTrue(output, output.contains(unlisted("android.permission.CAMERA")));
    }

    @Test
    public void theMergedManifestIsHandedOnByteForByte() throws IOException {
        fixture.writeAppBuildFile(
                "",
                String.join(
                        "\n",
                        "tasks.register(\"compareTransform\") {",
                        "    val check = tasks.named(",
                        "        \"checkPermissionsDebug\","
                                + " dev.framebind.gradle.CheckPermissionsTask::class.java)",
                        "    val input = check.flatMap { it.mergedManifest }",
                        "    val output = check.flatMap { it.mergedManifestOut }",
                        "    dependsOn(check)",
                        "    doLast {",
                        "        val same ="
                                + " input.get().asFile.readBytes().contentEquals(output.get().asFil"
                                + "e.readBytes())",
                        "        println(\"same=\" + same)",
                        "    }",
                        "}",
                        ""));
        String output = fixture.runner(":app:compareTransform",
                ":app:processDebugManifestForPackage").build().getOutput();
        assertTrue(output, output.contains("same=true\n"));
    }

    @Test
    public void aFailedCheckLeavesNoReportFromAnEarlierPass() throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION + CAMERA);
        fixture.write(
                "app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + "permission.android.permission.CAMERA = true\n");
        fixture.runner(":app:checkPermissionsDebug").build();
        File report = new File(fixture.app, "build/reports/permissions/Debug.txt");
        assertTrue(report.isFile());
        fixture.write("app/framebind-app.properties", GradleFixture.VALID_MANIFEST);
        fixture.runner(":app:checkPermissionsDebug").buildAndFail();
        assertTrue(!report.exists());
    }

    @Test
    public void listedPermissionPassesAndIsReported() throws IOException {
        fixture.writeAndroidManifest("app", GradleFixture.APP_APPLICATION + CAMERA);
        fixture.write(
                "app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + "permission.android.permission.CAMERA = true\n");
        BuildResult result = fixture.runner(":app:checkPermissionsDebug").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkPermissionsDebug").getOutcome());
        File report = new File(fixture.app, "build/reports/permissions/Debug.txt");
        assertEquals("android.permission.CAMERA\n", Files.readString(report.toPath()));
    }

    @Test
    public void permissionFromALibraryIsCaught() throws IOException {
        fixture.addLibrary(
                "    <uses-permission-sdk-m android:name=\"android.permission.RECORD_AUDIO\" />\n");
        String output = fixture.runner(":app:checkPermissionsRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(unlisted("android.permission.RECORD_AUDIO")));
    }

    @Test
    public void screenshotsAreRefusedInARelease() throws IOException {
        refuseScreenshotsInTheManifest();
        String output =
                fixture.runner(":app:checkAppManifestRelease", "-Pframebind.allowScreenshots=true")
                        .buildAndFail()
                        .getOutput();
        assertTrue(output, output.contains(screenshotsRefused()));
    }

    @Test
    public void screenshotsAreRefusedInAnyBuildTypeThatIsNotDebuggable() throws IOException {
        refuseScreenshotsInTheManifest();
        fixture.writeAppBuildFile("buildTypes { create(\"staging\") { isDebuggable = false } }\n",
                "");
        String output =
                fixture.runner(":app:checkAppManifestStaging", "-Pframebind.allowScreenshots=true")
                        .buildAndFail()
                        .getOutput();
        assertTrue(output, output.contains(screenshotsRefused()));
    }

    @Test
    public void aBuildTypesOwnScreenshotFieldIsRefusedWhenNotDebuggable() throws IOException {
        refuseScreenshotsInTheManifest();
        fixture.writeAppBuildFile(
                "buildTypes { create(\"staging\") { isDebuggable = false;"
                        + " buildConfigField(\"boolean\", \"ALLOW_SCREENSHOTS\", \"true\") } }\n",
                "");
        String output = fixture.runner(":app:checkAppManifestStaging").buildAndFail().getOutput();
        assertTrue(output, output.contains(screenshotsRefused()));
    }

    @Test
    public void anExpressionThatIsNotFalseIsRefusedWhenNotDebuggable() throws IOException {
        refuseScreenshotsInTheManifest();
        fixture.writeAppBuildFile(
                "buildTypes { getByName(\"release\") {"
                        + " buildConfigField(\"boolean\", \"ALLOW_SCREENSHOTS\", \"!false\") } }\n",
                "");
        String output = fixture.runner(":app:checkAppManifestRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(screenshotsRefused()));
    }

    @Test
    public void aFlavoursFieldUnderABuildTypeWithNoneIsRefused() throws IOException {
        refuseScreenshotsInTheManifest();
        fixture.writeAppBuildFile(
                "flavorDimensions += \"tier\"\n"
                        + "productFlavors { create(\"paid\") { dimension = \"tier\";"
                        + " buildConfigField(\"boolean\", \"ALLOW_SCREENSHOTS\", \"true\") } }\n",
                "");
        String output = fixture.runner(
                ":app:checkAppManifestPaidRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(screenshotsRefused()));
    }

    @Test
    public void screenshotsAreNotRefusedInADebuggableBuild() throws IOException {
        refuseScreenshotsInTheManifest();
        BuildResult result =
                fixture.runner(":app:checkAppManifestDebug",
                        "-Pframebind.allowScreenshots=true").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkAppManifestDebug").getOutcome());
    }

    @Test
    public void releaseWithoutTheScreenshotPropertyPasses() throws IOException {
        refuseScreenshotsInTheManifest();
        BuildResult result = fixture.runner(":app:checkAppManifestRelease").build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkAppManifestRelease").getOutcome());
    }

    @Test
    public void applicationIdSuffixFails() throws IOException {
        fixture.writeAppBuildFile(
                "buildTypes { getByName(\"debug\") { applicationIdSuffix = \".dev\" } }\n", "");
        String output = fixture.runner(":app:checkAppManifestDebug").buildAndFail().getOutput();
        assertTrue(output, output.contains(applicationIdChanged("debug")));
    }

    @Test
    public void applicationIdSetByAVariantCallbackFails() throws IOException {
        fixture.writeAppBuildFile(
                "",
                "androidComponents { onVariants { it.applicationId.set(\"dev.framebind.other\") }"
                        + " }\n");
        String output = fixture.runner(":app:checkAppManifestRelease").buildAndFail().getOutput();
        assertTrue(output, output.contains(applicationIdChanged("release")));
        assertTrue(output, !output.contains("dev.framebind.other"));
    }

    private void refuseScreenshotsInTheManifest() throws IOException {
        fixture.write("app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + "app.allow-screenshots = false\n");
    }

    private String unlisted(String permission) {
        return "framebind-app: "
                + fixture.manifest().getPath()
                + ": permission."
                + permission
                + ": requested by the merged manifest but not listed. Remove it from the module"
                + " that"
                + " declares it, or list it after review; the merge report in "
                + new File(fixture.app, "build/outputs/logs").getPath()
                + " names the manifest that declared it";
    }

    private String screenshotsRefused() {
        return "framebind-app: "
                + fixture.manifest().getPath()
                + ": app.allow-screenshots: this app allows no screenshots in a build that is not"
                + " debuggable; drop --allow-screenshots or the build's ALLOW_SCREENSHOTS field";
    }

    private String applicationIdChanged(String variant) {
        return "framebind-app: "
                + fixture.buildFile().getPath()
                + ": applicationId: the "
                + variant
                + " variant's final application id differs from app.android.id in the app's"
                + " manifest;"
                + " remove the variant's applicationIdSuffix or its own applicationId";
    }
}
