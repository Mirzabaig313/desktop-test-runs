package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The rules a variant's merged Android manifest must meet (task 2e): the launcher activity, the
 * backup and cleartext settings, and no exported component other than the launcher. Each case is
 * an XML fixture in {@code src/test/resources/merged-manifests/rules/}.
 */
public class MergedManifestRulesTest {
    /** Where each case's merged manifest is copied. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String LAUNCHER = "activity[dev.framebind.example.MainActivity]";

    @Test
    public void manifestValid() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("valid"), NOT_DEBUGGABLE, LOGS,
                APP_LAUNCHER));
    }

    @Test
    public void aReleaseWithoutMemtagModeFails() throws IOException {
        assertProblems("no-memtag-mode", MEMTAG, MEMTAG_MISSING);
    }

    @Test
    public void everyNamedMemtagModePassesInRelease() throws IOException {
        for (String mode : List.of("off", "default", "async", "sync")) {
            File file = writeManifest("mode-" + mode, withMemtagMode(mode));
            assertEquals(
                    mode,
                    List.of(),
                    MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        }
    }

    @Test
    public void aDebugWithoutMemtagModePasses() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("no-memtag-mode"), DEBUGGABLE,
                LOGS, APP_LAUNCHER));
    }

    @Test
    public void aDebugWithSyncPasses() throws IOException {
        File file = writeManifest("debug-sync", withMemtagMode("sync"));
        assertEquals(List.of(), MergedManifestRules.problems(file, DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aMemtagModeThatIsNotAnExactNameIsRefusedInEveryVariant() throws IOException {
        // A resource, an unresolved placeholder, another case or spacing may mean anything, or
        // nothing, to the platform; the message never repeats the value.
        for (String value : List.of("ASYNC", "@string/mode", "${framebindMemtag}", "", " async")) {
            for (boolean debuggable : List.of(NOT_DEBUGGABLE, DEBUGGABLE)) {
                File file = writeManifest("unknown-mode", withMemtagMode(value));
                assertEquals(
                        "[" + value + "] debuggable=" + debuggable,
                        List.of(FailureMessage.of(file, MEMTAG, MEMTAG_UNKNOWN)),
                        MergedManifestRules.problems(file, debuggable, LOGS, APP_LAUNCHER));
                Files.delete(file.toPath());
            }
        }
    }

    @Test
    public void aProcessWeakerThanTheApplicationFails() throws IOException {
        List<String> wrong = new ArrayList<>();
        // Each pair: the application's mode, the process's weaker one.
        for (String[] pair : new String[][] {
            {"async", "off"}, {"sync", "async"}, {"sync", "off"}, {"default", "off"}}) {
            File file = writeManifest("weaker", withProcessMode(pair[0], pair[1]));
            if (!List.of(FailureMessage.of(file, PROCESS_MEMTAG, PROCESS_WEAKER + REPORT_HINT))
                    .equals(MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS,
                            APP_LAUNCHER))) {
                wrong.add(pair[0] + "/" + pair[1]);
            }
        }
        assertEquals("pairs not refused as the one problem", List.of(), wrong);
    }

    @Test
    public void aProcessWithDefaultInheritsTheApplicationsModeAndPasses() throws IOException {
        // The platform reads a process's "default" as "not set": the process runs with the
        // application's mode, so it is no gap under any application mode.
        for (String mode : List.of("off", "default", "async", "sync")) {
            File file = writeManifest("inherit", withProcessMode(mode, "default"));
            assertEquals(
                    mode,
                    List.of(),
                    MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        }
    }

    @Test
    public void manyWeakProcessesAreOneLine() throws IOException {
        String twoProcesses =
                "<processes><process android:process=\":a\" android:memtagMode=\"off\" />"
                        + "<process android:process=\":b\" android:memtagMode=\"off\" />"
                        + "</processes>";
        File file = writeManifest("two-weak", insertAtEnd(withMemtagMode("async"), "application",
                twoProcesses));
        assertEquals(
                List.of(FailureMessage.of(file, PROCESS_MEMTAG, PROCESS_WEAKER + REPORT_HINT)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aProcessAsStrongAsOrStrongerThanTheApplicationPasses() throws IOException {
        for (String[] pair : new String[][] {
            {"off", "off"}, {"off", "default"}, {"off", "sync"}, {"default", "default"},
            {"default", "async"}, {"async", "async"}, {"async", "sync"}, {"sync", "sync"}}) {
            File file = writeManifest("stronger", withProcessMode(pair[0], pair[1]));
            assertEquals(
                    pair[0] + "/" + pair[1],
                    List.of(),
                    MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        }
    }

    @Test
    public void aProcessWithoutMemtagModeKeepsTheApplicationsPassing() throws IOException {
        File file = writeManifest("process-bare", appWith("application",
                "<processes><process android:process=\":worker\" /></processes>"));
        assertEquals(List.of(), MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS,
                APP_LAUNCHER));
    }

    @Test
    public void aProcessWithAnUnknownMemtagModeFails() throws IOException {
        File file = writeManifest("process-unknown", withProcessMode("async", "ASYNC"));
        assertEquals(
                List.of(FailureMessage.of(file, PROCESS_MEMTAG, MEMTAG_UNKNOWN + REPORT_HINT)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aDebugProcessWeakerThanTheApplicationFailsToo() throws IOException {
        File file = writeManifest("debug-weaker", withProcessMode("sync", "off"));
        assertEquals(
                List.of(FailureMessage.of(file, PROCESS_MEMTAG, PROCESS_WEAKER + REPORT_HINT)),
                MergedManifestRules.problems(file, DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aReleaseWhoseOwnManifestsNameNoMemtagModeFailsWhateverALibrarySupplied()
            throws IOException {
        // The merged manifest carries a library's "off", copied in because the app set none.
        File mergedFile = writeManifest("library-off", withMemtagMode("off"));
        File own = writeManifest("own", withMemtagMode("async").replace(
                "android:memtagMode=\"async\"", ""));
        assertEquals(
                List.of(FailureMessage.of(own, MEMTAG, MEMTAG_NOT_IN_OWN_MANIFESTS)),
                MergedManifestRules.problems(mergedFile, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER,
                        List.of(own)));
    }

    @Test
    public void aMemtagModeInAnyOfTheOwnManifestsMeetsTheRule() throws IOException {
        File main = writeManifest("main", withMemtagMode("async").replace(
                "android:memtagMode=\"async\"", ""));
        File overlay = writeManifest("overlay", "<manifest xmlns:android="
                + "\"http://schemas.android.com/apk/res/android\"><application"
                + " android:memtagMode=\"sync\" /></manifest>");
        File placeholder = writeManifest("placeholder", "<manifest xmlns:android="
                + "\"http://schemas.android.com/apk/res/android\"><application"
                + " android:memtagMode=\"${framebindMemtag}\" /></manifest>");
        File absent = new File(folder.getRoot(), "no-such-overlay.xml");
        File mergedFile = writeManifest("merged-async", withMemtagMode("async"));
        for (List<File> own : List.of(
                List.of(main, absent, overlay), List.of(placeholder), List.of(absent, overlay))) {
            assertEquals(
                    own.toString(),
                    List.of(),
                    MergedManifestRules.problems(mergedFile, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER,
                            own));
        }
    }

    @Test
    public void aDebugNeedsNoMemtagModeInTheOwnManifests() throws IOException {
        File own = writeManifest("own-debug", withMemtagMode("async").replace(
                "android:memtagMode=\"async\"", ""));
        File mergedFile = writeManifest("library-off-debug", withMemtagMode("off"));
        assertEquals(List.of(), MergedManifestRules.problems(mergedFile, DEBUGGABLE, LOGS,
                APP_LAUNCHER, List.of(own)));
    }

    @Test
    public void aMemtagModeMissingEverywhereIsOneLine() throws IOException {
        File own = writeManifest("own-none", fixtureText("no-memtag-mode"));
        File mergedFile = merged("no-memtag-mode");
        assertEquals(
                List.of(FailureMessage.of(mergedFile, MEMTAG, MEMTAG_MISSING)),
                MergedManifestRules.problems(mergedFile, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER,
                        List.of(own)));
    }

    @Test
    public void theTestApkNeedsNoMemtagModeAndMayTurnItOff() throws IOException {
        // The test APK is never shipped and its default manifest names none: no rule reads it.
        assertEquals(List.of(), MergedManifestRules.testApkProblems(merged("test-apk-valid"), LOGS));
        File file = writeManifest("test-apk-off", testApkWith("application",
                "<processes><process android:process=\":t\" android:memtagMode=\"off\" />"
                        + "</processes>").replace("extractNativeLibs=\"false\"",
                                "extractNativeLibs=\"false\" android:memtagMode=\"off\""));
        assertEquals(List.of(), MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void internetWithTheNetworkConfigAndNoCleartextPasses() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("internet-valid"),
                NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void noAllowBackupFalse() throws IOException {
        assertProblems(
                "no-allow-backup-false",
                "application.android:allowBackup",
                "must be \"false\": a backup copies the app's data off the device");
    }

    @Test
    public void noDataExtractionRules() throws IOException {
        assertProblems(
                "no-data-extraction-rules",
                "application.android:dataExtractionRules",
                "is missing; it names the rules that keep the app's data out of cloud backups and"
                        + " device"
                        + " transfers");
    }

    @Test
    public void cleartextTrue() throws IOException {
        assertProblems("cleartext-true", "application.android:usesCleartextTraffic",
                CLEARTEXT_NOT_FALSE);
    }

    @Test
    public void cleartextAsAResourceIsRefused() throws IOException {
        assertProblems("cleartext-bool", "application.android:usesCleartextTraffic",
                CLEARTEXT_NOT_FALSE);
    }

    @Test
    public void cleartextTrueWithInternetIsReportedOnce() throws IOException {
        assertProblems("cleartext-true-with-internet", "application.android:usesCleartextTraffic",
                CLEARTEXT_NOT_FALSE);
    }

    @Test
    public void internetRequestedWithTheSdkMTagCountsToo() throws IOException {
        File file = merged("internet-sdk-m-without-network-config");
        assertEquals(
                List.of(
                        FailureMessage.of(file, "application.android:networkSecurityConfig",
                                NO_CONFIG),
                        FailureMessage.of(file, "application.android:usesCleartextTraffic",
                                CLEARTEXT_UNSET)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void internetWithoutNetworkConfig() throws IOException {
        assertProblems("internet-without-network-config",
                "application.android:networkSecurityConfig", NO_CONFIG);
    }

    @Test
    public void internetRequestedWithTheSdk23TagCountsToo() throws IOException {
        File file = merged("internet-sdk-23-without-network-config");
        assertEquals(
                List.of(
                        FailureMessage.of(file, "application.android:networkSecurityConfig",
                                NO_CONFIG),
                        FailureMessage.of(file, "application.android:usesCleartextTraffic",
                                CLEARTEXT_UNSET)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void internetWithCleartextUnset() throws IOException {
        assertProblems("internet-with-cleartext-unset", "application.android:usesCleartextTraffic",
                CLEARTEXT_UNSET);
    }

    @Test
    public void secondExportedComponent() throws IOException {
        assertProblems(
                "second-exported-component",
                "receiver[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void anExportedServiceFails() throws IOException {
        assertProblems("exported-service", "service[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void anExportedProviderFails() throws IOException {
        assertProblems("exported-provider", "provider[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void anExportedActivityThatIsNotTheLauncherFails() throws IOException {
        assertProblems("exported-activity", "activity[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void exportedAsAResourceIsRefused() throws IOException {
        assertProblems("exported-bool", "service[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void exportedInAnotherCaseIsRefused() throws IOException {
        assertProblems("exported-capital-true",
                "receiver[dev.framebind.example.Open].android:exported", EXPORTED);
    }

    @Test
    public void aReceiverWithAFilterAndNoExportedIsRefused() throws IOException {
        assertProblems(
                "receiver-filter-no-exported",
                "receiver[dev.framebind.example.Open].android:exported",
                EXPORTED_BY_FILTER);
    }

    @Test
    public void aServiceWithAFilterAndNoExportedIsRefused() throws IOException {
        assertProblems(
                "service-filter-no-exported",
                        "service[dev.framebind.example.Open].android:exported", EXPORTED_BY_FILTER);
    }

    @Test
    public void anotherPrefixBoundToTheAndroidNamespaceIsRead() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("other-prefix-valid"),
                NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        assertProblems("other-prefix-exported",
                "service[dev.framebind.example.Open].android:exported", EXPORTED);
    }

    @Test
    public void anExportedAttributeOutsideTheAndroidNamespaceIsNotRead() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("unprefixed-exported"),
                NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void launcherWithoutHardwareAccelerated() throws IOException {
        assertProblems(
                "launcher-no-hardware-accelerated",
                LAUNCHER + ".android:hardwareAccelerated",
                "must be \"false\": the host draws into the window's surface itself");
    }

    @Test
    public void launcherWithoutConfigChanges() throws IOException {
        assertProblems(
                "launcher-no-config-changes",
                LAUNCHER + ".android:configChanges",
                "lacks orientation, screenSize, smallestScreenSize, screenLayout; the host needs"
                        + " orientation,"
                        + " screenSize, smallestScreenSize and screenLayout");
    }

    @Test
    public void aRepeatedConfigChangeWithAllFourPasses() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("config-changes-repeated"),
                NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aRepeatedConfigChangeWithOneMissingReportsIt() throws IOException {
        assertProblems(
                "config-changes-repeated-missing",
                LAUNCHER + ".android:configChanges",
                "lacks screenLayout; the host needs orientation, screenSize, smallestScreenSize and"
                        + " screenLayout");
    }

    @Test
    public void debuggableTrueIsRefusedInAVariantThatIsNotDebuggable() throws IOException {
        assertProblems(
                "debuggable-true",
                "application.android:debuggable",
                "must be absent or \"false\" in a variant that is not debuggable");
    }

    @Test
    public void debuggableTruePassesInADebuggableVariant() throws IOException {
        assertEquals(List.of(), MergedManifestRules.problems(merged("debuggable-true"), true, LOGS,
                APP_LAUNCHER));
    }

    @Test
    public void aSharedUserIdIsRefused() throws IOException {
        assertProblems(
                "shared-user-id",
                "manifest.android:sharedUserId",
                "must be absent: it shares the app's data with other apps signed with the same"
                        + " key");
    }

    @Test
    public void aDirectBootAwareServiceIsRefused() throws IOException {
        assertProblems(
                "direct-boot-aware-service",
                "service[dev.framebind.example.Work].android:directBootAware",
                DIRECT_BOOT_AWARE + REPORT_HINT);
    }

    @Test
    public void aDirectBootAwareLauncherIsRefused() throws IOException {
        assertProblems("direct-boot-aware-launcher", LAUNCHER + ".android:directBootAware",
                DIRECT_BOOT_AWARE + REPORT_HINT);
    }

    @Test
    public void directBootAwareAsAResourceIsRefused() throws IOException {
        assertProblems(
                "direct-boot-aware-bool",
                "receiver[dev.framebind.example.Boot].android:directBootAware",
                DIRECT_BOOT_AWARE + REPORT_HINT);
    }

    @Test
    public void directBootAwareFalsePasses() throws IOException {
        assertEquals(
                List.of(),
                MergedManifestRules.problems(merged("direct-boot-aware-false"), NOT_DEBUGGABLE,
                        LOGS, APP_LAUNCHER));
    }

    @Test
    public void aDirectBootAwareApplicationIsRefused() throws IOException {
        assertProblems(
                "direct-boot-aware-application",
                "application.android:directBootAware",
                "must be absent or \"false\": it lets every component run before the user's first"
                        + " unlock");
    }

    @Test
    public void deviceProtectedStorageIsRefused() throws IOException {
        assertProblems(
                "device-protected-storage",
                "application.android:defaultToDeviceProtectedStorage",
                "must be absent or \"false\": it keeps the app's data in storage that opens before"
                        + " the user's"
                        + " first unlock");
    }

    @Test
    public void deviceProtectedStorageAndDirectBootFalsePass() throws IOException {
        assertEquals(
                List.of(),
                MergedManifestRules.problems(
                        merged("device-protected-storage-false"), NOT_DEBUGGABLE, LOGS,
                                APP_LAUNCHER));
    }

    @Test
    public void aDirectBootAwareComponentInTheTestApkIsRefused() throws IOException {
        File file = merged("test-apk-direct-boot-aware");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                "receiver[dev.framebind.example.test.Boot].android:directBootAware",
                                DIRECT_BOOT_AWARE + REPORT_HINT)),
                MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void anElementWithANamespaceIsRefusedInTheAppsManifest() throws IOException {
        List<String> wrong = new ArrayList<>();
        for (String[] namespaced : NAMESPACED_CASES) {
            File file = writeManifest(namespaced[0], appWith(namespaced[1], namespaced[2]));
            if (!List.of(FailureMessage.of(file, "namespaced-element", NAMESPACED + REPORT_HINT))
                    .equals(MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS,
                            APP_LAUNCHER))) {
                wrong.add(namespaced[0]);
            }
        }
        assertEquals("cases that are not refused as the one problem", List.of(), wrong);
    }

    @Test
    public void anElementWithANamespaceIsRefusedInTheTestApksManifest() throws IOException {
        List<String> wrong = new ArrayList<>();
        for (String[] namespaced : NAMESPACED_CASES) {
            File file =
                    writeManifest(
                            "test-" + namespaced[0], testApkWith(namespaced[1], namespaced[2]));
            if (!List.of(FailureMessage.of(file, "namespaced-element", NAMESPACED + REPORT_HINT))
                    .equals(MergedManifestRules.testApkProblems(file, LOGS))) {
                wrong.add(namespaced[0]);
            }
        }
        assertEquals("cases that are not refused as the one problem", List.of(), wrong);
    }

    @Test
    public void everyElementWithANamespaceIsCounted() throws IOException {
        File file =
                writeManifest(
                        "two-namespaced",
                        appWith(
                                "application",
                                NAMESPACED_CASES[0][2] + NAMESPACED_CASES[1][2]));
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                "namespaced-element",
                                "2 elements have an XML namespace; the rules read only elements"
                                        + " with none, so they would not see them; remove them"
                                        + REPORT_HINT)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aPermissionRequestWithANamespaceCountsAsARequest() throws IOException {
        File file = writeManifest("namespaced-permission", appWith("manifest", PERMISSION_CASE));
        assertEquals(
                Set.of("android.permission.CAMERA"), SafeXml.requestedPermissions(file));
    }

    @Test
    public void aManifestWhoseSizeCannotBeReadIsRefused() {
        File missing = new File(folder.getRoot(), "missing.xml");
        GradleException failure =
                assertThrows(GradleException.class, () -> SafeXml.parse(missing));
        assertEquals(
                FailureMessage.of(missing, "AndroidManifest.xml", "cannot be read"),
                failure.getMessage());
    }

    @Test
    public void aManifestPastTheSizeLimitIsRefused() throws IOException {
        File file = folder.newFile("large.xml");
        String valid = Files.readString(merged("valid").toPath());
        String padding = "<!--" + "x".repeat((int) SafeXml.MAX_BYTES) + "-->\n";
        Files.writeString(file.toPath(), valid.replace("<manifest ", padding + "<manifest "));
        GradleException failure =
                assertThrows(GradleException.class, () -> MergedManifestRules.problems(file,
                        NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        assertEquals(
                FailureMessage.of(
                        file, "AndroidManifest.xml",
                                "is larger than " + SafeXml.MAX_BYTES + " bytes, the most read"),
                failure.getMessage());
    }

    @Test
    public void anExportedActivityAliasFails() throws IOException {
        assertProblems("exported-alias",
                "activity-alias[dev.framebind.example.Alias].android:exported", EXPORTED);
    }

    @Test
    public void anEmptyExportedIsRefused() throws IOException {
        assertProblems("exported-empty", "service[dev.framebind.example.Open].android:exported",
                EXPORTED);
    }

    @Test
    public void anExportedFalseWithASpaceIsRefused() throws IOException {
        assertProblems("exported-space-false",
                "service[dev.framebind.example.Open].android:exported", EXPORTED);
    }

    @Test
    public void anAliasWithTheLauncherFilterIsRefusedAsASecondLauncher() throws IOException {
        // The alias is no launcher candidate: the real launcher stays the one, and the alias is
        // named as the second launcher it adds, not as an exported component.
        assertProblems(
                "alias-with-launcher-filter",
                "activity-alias[dev.framebind.example.Alias].intent-filter",
                SECOND_LAUNCHER);
    }

    @Test
    public void aLauncherAliasThatIsNotExportedIsStillASecondLauncher() throws IOException {
        assertProblems(
                "alias-launcher-not-exported",
                "activity-alias[dev.framebind.example.Alias].intent-filter",
                SECOND_LAUNCHER);
    }

    @Test
    public void aProviderInsideQueriesIsNotAComponent() throws IOException {
        assertEquals(
                List.of(),
                MergedManifestRules.problems(
                        merged("queries-provider"), NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aProviderNestedInAnotherElementIsStillRead() throws IOException {
        assertProblems(
                "provider-nested-elsewhere",
                "provider[dev.framebind.example.Hidden].android:exported",
                "is missing on a provider, which exports it when the target SDK is 16 or lower;"
                        + " set it to \"false\""
                        + REPORT_HINT);
    }

    @Test
    public void cleartextTrafficInTheTestApkIsRefused() throws IOException {
        File file = merged("test-apk-cleartext");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file, "application.android:usesCleartextTraffic",
                                CLEARTEXT_NOT_FALSE)),
                MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void extractNativeLibsInTheTestApkMustBeFalse() throws IOException {
        // An absent attribute means true, and AGP writes the attribute itself: the test APK is
        // held to the app's rule.
        for (String name :
                List.of("test-apk-extract-native-libs", "test-apk-no-extract-native-libs")) {
            File file = merged(name);
            assertEquals(
                    name,
                    List.of(
                            FailureMessage.of(
                                    file, "application.android:extractNativeLibs",
                                    EXTRACT_NATIVE_LIBS)),
                    MergedManifestRules.testApkProblems(file, LOGS));
        }
    }

    @Test
    public void aComponentOutsideTheApplicationIsStillRead() throws IOException {
        assertProblems(
                "component-outside-application",
                        "receiver[dev.framebind.example.Outside].android:exported", EXPORTED);
    }

    @Test
    public void aProviderWithoutExportedIsRefused() throws IOException {
        assertProblems(
                "provider-no-exported",
                "provider[dev.framebind.example.Files].android:exported",
                "is missing on a provider, which exports it when the target SDK is 16 or lower; set"
                        + " it to"
                        + " \"false\""
                        + REPORT_HINT);
    }

    @Test
    public void aProviderThatGrantsUriPermissionsIsRefused() throws IOException {
        assertProblems(
                "provider-grant-uri-permissions",
                "provider[dev.framebind.example.Files].android:grantUriPermissions",
                "must be absent or \"false\": " + GRANTS + REPORT_HINT);
    }

    @Test
    public void aProviderWithGrantUriPermissionsFalsePasses() throws IOException {
        assertEquals(
                List.of(),
                MergedManifestRules.problems(merged("provider-grant-uri-permissions-false"),
                        NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void aProviderWithAGrantUriPermissionChildIsRefused() throws IOException {
        assertProblems(
                "provider-grant-uri-permission-child",
                "provider[dev.framebind.example.Files].grant-uri-permission",
                "must be absent: " + GRANTS + REPORT_HINT);
    }

    @Test
    public void aSecondIntentFilterOnTheLauncherIsRefused() throws IOException {
        assertProblems("launcher-second-filter", LAUNCHER + ".intent-filter", LAUNCHER_FILTER);
    }

    @Test
    public void dataInTheLauncherFilterIsRefused() throws IOException {
        assertProblems("launcher-filter-with-data", LAUNCHER + ".intent-filter", LAUNCHER_FILTER);
    }

    @Test
    public void anotherCategoryInTheLauncherFilterIsRefused() throws IOException {
        assertProblems("launcher-filter-extra-category", LAUNCHER + ".intent-filter",
                LAUNCHER_FILTER);
    }

    @Test
    public void anotherActionInTheLauncherFilterIsRefused() throws IOException {
        assertProblems("launcher-filter-extra-action", LAUNCHER + ".intent-filter",
                LAUNCHER_FILTER);
    }

    @Test
    public void extractNativeLibsMissingIsRefused() throws IOException {
        assertProblems("no-extract-native-libs", "application.android:extractNativeLibs",
                EXTRACT_NATIVE_LIBS);
    }

    @Test
    public void extractNativeLibsTrueIsRefused() throws IOException {
        assertProblems("extract-native-libs-true", "application.android:extractNativeLibs",
                EXTRACT_NATIVE_LIBS);
    }

    @Test
    public void aLauncherTheAppDoesNotDeclareIsRefused() throws IOException {
        // A library's launcher replaced the app's, or the app declares another one.
        File file = merged("valid");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                LAUNCHER + ".android:name",
                                "is not the launcher activity the app module's own manifest"
                                        + " declares; a library"
                                        + " cannot add or replace the launcher"
                                        + REPORT_HINT)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, Set.of(
                        "dev.framebind.example.Other")));
    }

    @Test
    public void anAppThatDeclaresNoLauncherFails() throws IOException {
        File file = merged("valid");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                "activity",
                                "the app module's own manifests declare no launcher activity;"
                                        + " declare it in the app"
                                        + " module, not in a library"
                                        + REPORT_HINT)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, Set.of()));
    }

    @Test
    public void theAppsDeclaredLauncherIsResolvedAgainstTheNamespace() throws IOException {
        for (String name : List.of(".MainActivity", "MainActivity",
                "dev.framebind.example.MainActivity")) {
            File source = folder.newFile("source-" + name.length() + ".xml");
            Files.writeString(
                    source.toPath(),
                    "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                            + "  <application>\n"
                            + "    <activity android:name=\""
                            + name
                            + "\" android:exported=\"true\">\n"
                            + "      <intent-filter>\n"
                            + "        <action android:name=\"android.intent.action.MAIN\" />\n"
                            + "        <category android:name=\"android.intent.category.LAUNCHER\""
                            + " />\n"
                            + "      </intent-filter>\n"
                            + "    </activity>\n"
                            + "    <activity android:name=\".NotALauncher\" />\n"
                            + "  </application>\n"
                            + "</manifest>\n");
            assertEquals(
                    name,
                    APP_LAUNCHER,
                    MergedManifestRules.declaredLaunchers(
                            List.of(source, new File(folder.getRoot(), "absent.xml")),
                                    "dev.framebind.example"));
        }
    }

    @Test
    public void aDeclaredLauncherNamedByAPlaceholderIsRefusedNamingTheCause() throws IOException {
        // The merger resolves ${applicationId}; the plugin does not, and must not read the
        // placeholder as the class name "${applicationId}.Main".
        File source = folder.newFile("placeholder-source.xml");
        Files.writeString(
                source.toPath(),
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                        + "  <application>\n"
                        + "    <activity android:name=\"${applicationId}.Main\">\n"
                        + "      <intent-filter>\n"
                        + "        <action android:name=\"android.intent.action.MAIN\" />\n"
                        + "        <category android:name=\"android.intent.category.LAUNCHER\" />\n"
                        + "      </intent-filter>\n"
                        + "    </activity>\n"
                        + "  </application>\n"
                        + "</manifest>\n");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                MergedManifestRules.declaredLaunchers(
                                        List.of(source), "dev.framebind.example"));
        assertEquals(
                FailureMessage.of(
                        source,
                        "activity[${applicationId}.Main].android:name",
                        "holds a manifest placeholder, which the plugin does not resolve; write"
                                + " the launcher's full class name"),
                failure.getMessage());
    }

    @Test
    public void theTestApksDefaultManifestPasses() throws IOException {
        // As AGP 9.5.1 writes it for the gallery: no launcher, no backup settings, a debuggable
        // flag and extractNativeLibs="false".
        assertEquals(List.of(), MergedManifestRules.testApkProblems(merged("test-apk-valid"),
                LOGS));
    }

    @Test
    public void anExportedComponentInTheTestApkIsRefused() throws IOException {
        File file = merged("test-apk-exported-receiver");
        assertEquals(
                List.of(FailureMessage.of(file,
                        "receiver[dev.framebind.example.test.Open].android:exported", EXPORTED)),
                MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void aProviderThatGrantsUriPermissionsInTheTestApkIsRefused() throws IOException {
        File file = merged("test-apk-provider-grants");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                "provider[dev.framebind.example.test.Files].android:grantUriPermiss"
                                        + "ions",
                                "must be absent or \"false\": " + GRANTS + REPORT_HINT)),
                MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void aSharedUserIdInTheTestApkIsRefused() throws IOException {
        File file = merged("test-apk-shared-user-id");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                file,
                                "manifest.android:sharedUserId",
                                "must be absent: it shares the app's data with other apps signed"
                                        + " with the same key")),
                MergedManifestRules.testApkProblems(file, LOGS));
    }

    @Test
    public void launcherAccelerated() throws IOException {
        assertProblems(
                "launcher-accelerated",
                LAUNCHER + ".android:hardwareAccelerated",
                "must be \"false\": the host draws into the window's surface itself");
    }

    @Test
    public void configChangesWithoutScreenLayout() throws IOException {
        assertProblems(
                "config-changes-without-screen-layout",
                LAUNCHER + ".android:configChanges",
                "lacks screenLayout; the host needs orientation, screenSize, smallestScreenSize and"
                        + " screenLayout");
    }

    @Test
    public void noLauncher() throws IOException {
        assertProblems(
                "no-launcher",
                "activity",
                "no activity has an intent-filter with android.intent.action.MAIN and"
                        + " android.intent.category.LAUNCHER; the app needs one");
    }

    @Test
    public void twoLaunchers() throws IOException {
        assertProblems(
                "two-launchers",
                "activity",
                "2 activities have an intent-filter with android.intent.action.MAIN and"
                        + " android.intent.category.LAUNCHER; the app needs exactly one");
    }

    @Test
    public void noApplication() throws IOException {
        assertProblems("no-application", "application",
                "the merged manifest has no application element");
    }

    @Test
    public void twoApplications() throws IOException {
        assertProblems("two-applications", "application",
                "the merged manifest has 2 application elements");
    }

    @Test
    public void aNameCutInsideASurrogatePairDropsTheWholePair() {
        String pair = new String(Character.toChars(0x1D400));
        String name = "b".repeat(MergedManifestRules.MAX_NAME_SHOWN - 1) + pair + "c";
        assertEquals(
                "b".repeat(MergedManifestRules.MAX_NAME_SHOWN - 1) + "...",
                MergedManifestRules.shownName(name));
    }

    @Test
    public void aComponentNameIsCutAndEscapedInTheKey() throws IOException {
        String name = "a\n" + "b".repeat(MergedManifestRules.MAX_NAME_SHOWN);
        File file = folder.newFile("long-name.xml");
        Files.writeString(
                file.toPath(),
                Files.readString(merged("second-exported-component").toPath())
                        .replace("dev.framebind.example.Open", name.replace("\n", "&#10;")));
        String shown = "a\n" + "b".repeat(MergedManifestRules.MAX_NAME_SHOWN - 2) + "...";
        assertEquals(
                List.of(FailureMessage.of(file, "receiver[" + shown + "].android:exported",
                        EXPORTED)),
                MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    @Test
    public void theCheckFailsWithEveryProblemOnItsOwnLine() throws IOException {
        File file = merged("internet-sdk-23-without-network-config");
        GradleException failure =
                assertThrows(GradleException.class, () -> MergedManifestRules.check(file,
                        NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
        assertEquals(String.join("\n", MergedManifestRules.problems(file, NOT_DEBUGGABLE, LOGS,
                APP_LAUNCHER)), failure.getMessage());
    }

    @Test
    public void theCheckPassesAValidManifest() throws IOException {
        MergedManifestRules.check(merged("valid"), NOT_DEBUGGABLE, LOGS, APP_LAUNCHER);
    }

    private static final String REPORT_HINT =
            "; the merge report in /a/app/build/outputs/logs names the manifest that declared it";
    private static final String NO_CONFIG =
            "is missing; an app that requests android.permission.INTERNET names its network"
                    + " security config";
    private static final String CLEARTEXT_UNSET =
            "must be \"false\" in an app that requests android.permission.INTERNET";
    private static final String EXPORTED =
            "must be \"false\": only the launcher activity is exported" + REPORT_HINT;
    private static final String EXPORTED_BY_FILTER =
            "is missing on a component with an intent-filter, which exports it when the target SDK"
                    + " is below 31;"
                    + " set it to \"false\""
                    + REPORT_HINT;
    private static final String CLEARTEXT_NOT_FALSE =
            "must be \"false\" or absent: the app sends nothing unencrypted";
    private static final String GRANTS =
            "it lets the app hand other apps access to the provider's data through a granted URI";
    private static final String LAUNCHER_FILTER =
            "the launcher may have one intent-filter, with the action MAIN and the category"
                    + " LAUNCHER and"
                    + " nothing else; any other filter, action, category or data is an entry point"
                    + " other apps and"
                    + " web pages can start, and deep links are refused until a rule for them is"
                    + " designed";
    private static final String EXTRACT_NATIVE_LIBS =
            "must be \"false\": the native libraries stay inside the APK, mapped, not copied to"
                    + " disk; remove"
                    + " packaging.jniLibs.useLegacyPackaging";
    private static final String DIRECT_BOOT_AWARE =
            "must be absent or \"false\": a direct-boot-aware component runs before the user's"
                    + " first unlock";
    private static final String SECOND_LAUNCHER =
            "holds MAIN and LAUNCHER: the alias is a second launcher beside the app's own launcher"
                    + " activity; remove the filter or the alias"
                    + REPORT_HINT;
    private static final String NAMESPACED =
            "an element has an XML namespace; the rules read only elements with none, so they would"
                    + " not see it; remove it";
    private static final String PERMISSION_CASE =
            "<x:uses-permission xmlns:x=\"urn:x\" android:name=\"android.permission.CAMERA\" />";
    /**
     * Each case: its name, where the element goes ({@code application} or {@code manifest}, after
     * the application's last child) and the element, which passes every other rule.
     */
    private static final String[][] NAMESPACED_CASES = {
        {
            "x-activity",
            "application",
            "<x:activity xmlns:x=\"urn:x\" android:name=\"dev.framebind.example.Open\""
                    + " android:exported=\"true\"><intent-filter><action"
                    + " android:name=\"android.intent.action.VIEW\" /></intent-filter>"
                    + "</x:activity>"
        },
        {
            "x-provider",
            "application",
            "<x:provider xmlns:x=\"urn:x\" android:name=\"dev.framebind.example.Open\""
                    + " android:authorities=\"open\" android:exported=\"true\""
                    + " android:grantUriPermissions=\"true\" />"
        },
        {
            "x-grant-uri-permission",
            "application",
            "<provider android:name=\"dev.framebind.example.Shared\""
                    + " android:authorities=\"shared\" android:exported=\"false\">"
                    + "<x:grant-uri-permission xmlns:x=\"urn:x\" android:path=\"/\" /></provider>"
        },
        {
            "x-intent-filter",
            "application",
            "<receiver android:name=\"dev.framebind.example.Filtered\""
                    + " android:exported=\"false\"><x:intent-filter xmlns:x=\"urn:x\"><action"
                    + " android:name=\"dev.framebind.example.GO\" /></x:intent-filter></receiver>"
        },
        {
            "x-process",
            "application",
            "<x:process xmlns:x=\"urn:x\" android:process=\":p\" android:memtagMode=\"off\" />"
        },
        {"x-uses-permission", "manifest", PERMISSION_CASE},
        {
            "x-application",
            "manifest",
            "<x:application xmlns:x=\"urn:x\" android:allowBackup=\"true\" />"
        },
    };
    private static final String MEMTAG = "application.android:memtagMode";
    private static final String PROCESS_MEMTAG = "process.android:memtagMode";
    private static final String MEMTAG_MISSING =
            "is missing; a release build names its memory tagging mode: off, default, async or"
                    + " sync (off is allowed, forgetting it is not)";
    private static final String MEMTAG_NOT_IN_OWN_MANIFESTS =
            "is not set in the app module's own manifests; a library's value is merged in when the"
                    + " app sets none, so a release build needs the app to name its memory tagging"
                    + " mode itself: off, default, async or sync, or a placeholder that resolves to"
                    + " one";
    private static final String MEMTAG_UNKNOWN =
            "must be exactly one of off, default, async or sync";
    private static final String PROCESS_WEAKER =
            "must not be weaker than the application's memtagMode, from weakest to strongest off,"
                    + " default, async, sync: a process with less tagging than the app is a gap in"
                    + " it";
    private static final boolean DEBUGGABLE = true;
    private static final boolean NOT_DEBUGGABLE = false;
    /** The launcher the fixtures' app module declares in its own manifest. */
    private static final Set<String> APP_LAUNCHER = Set.of("dev.framebind.example.MainActivity");
    private static final File LOGS = new File("/a/app/build/outputs/logs");

    private void assertProblems(String fixture, String key, String what) throws IOException {
        File file = merged(fixture);
        assertEquals(List.of(FailureMessage.of(file, key, what)), MergedManifestRules.problems(file,
                NOT_DEBUGGABLE, LOGS, APP_LAUNCHER));
    }

    /** The valid app manifest with the application's {@code memtagMode} set to {@code value}. */
    private String withMemtagMode(String value) throws IOException {
        return fixtureText("valid")
                .replace("android:memtagMode=\"async\"", "android:memtagMode=\"" + value + "\"");
    }

    /** {@link #withMemtagMode} for the application, plus one process with {@code processMode}. */
    private String withProcessMode(String applicationMode, String processMode)
            throws IOException {
        String process =
                "<processes><process android:process=\":worker\" android:memtagMode=\""
                        + processMode + "\" /></processes>";
        return insertAtEnd(withMemtagMode(applicationMode), "application", process);
    }

    /** The valid app manifest with {@code element} added inside {@code parent}, at its end. */
    private String appWith(String parent, String element) throws IOException {
        return insertAtEnd(fixtureText("valid"), parent, element);
    }

    /** The test APK's default manifest, its application opened, with {@code element} added. */
    private String testApkWith(String parent, String element) throws IOException {
        String base =
                fixtureText("test-apk-valid")
                        .replace(
                                "extractNativeLibs=\"false\" />",
                                "extractNativeLibs=\"false\"></application>");
        return insertAtEnd(base, parent, element);
    }

    private static String insertAtEnd(String manifest, String parent, String element) {
        String closing = "</" + parent + ">";
        int at = manifest.lastIndexOf(closing);
        return manifest.substring(0, at) + element + "\n" + manifest.substring(at);
    }

    private File writeManifest(String name, String text) throws IOException {
        File file = new File(folder.getRoot().getCanonicalFile(), name + ".xml");
        Files.writeString(file.toPath(), text);
        return file;
    }

    private String fixtureText(String name) throws IOException {
        try (InputStream in = getClass().getResourceAsStream(
                "/merged-manifests/rules/" + name + ".xml")) {
            if (in == null) {
                throw new IOException("no fixture " + name);
            }
            return new String(in.readAllBytes(), java.nio.charset.StandardCharsets.UTF_8);
        }
    }

    private File merged(String name) throws IOException {
        File file = new File(folder.getRoot().getCanonicalFile(), name + ".xml");
        try (InputStream in = getClass().getResourceAsStream(
                "/merged-manifests/rules/" + name + ".xml")) {
            if (in == null) {
                throw new IOException("no fixture " + name);
            }
            Files.copy(in, file.toPath());
        }
        return file;
    }
}
