package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.Node;
import org.w3c.dom.NodeList;

/**
 * The rules a variant's merged Android manifest must meet: one launcher activity as
 * the host needs it, no backup, data extraction rules, no cleartext traffic, a network security
 * config in an app that requests {@code INTERNET}, no exported component but the launcher, no
 * entry point on the launcher but MAIN and LAUNCHER, no provider that grants URI permissions,
 * native libraries kept inside the APK, no debuggable flag in a variant that is not debuggable,
 * no shared user id, and nothing that runs or keeps data before the user's first unlock
 * ({@code directBootAware}, {@code defaultToDeviceProtectedStorage}), and in a release variant a
 * named memory tagging mode ({@code memtagMode}) that no process weakens. No element has an XML
 * namespace: every rule finds its elements by their plain tag name, so a namespaced one would pass
 * them all unseen. The rules read the manifest; they change nothing in it.
 *
 * <p>Each failure names the merged manifest, the element and the attribute. An element is named
 * by its tag and its {@code android:name} (a class name, not a manifest value), cut to
 * {@link #MAX_NAME_SHOWN} UTF-16 units, then escaped.
 */
final class MergedManifestRules {
    /** The longest component name a message shows; a longer one is cut and ends in {@code ...}. */
    static final int MAX_NAME_SHOWN = 200;

    /** The tags of the components an app can export. */
    private static final List<String> COMPONENT_TAGS =
            List.of("activity", "activity-alias", "service", "receiver", "provider");

    /**
     * The {@code configChanges} names {@code HostActivity} needs (the host's
     * {@code ManifestCheck}).
     */
    private static final List<String> HOST_CONFIG_CHANGES =
            List.of("orientation", "screenSize", "smallestScreenSize", "screenLayout");

    /**
     * The values {@code android:memtagMode} takes on {@code <application>}, from the weakest
     * tagging to the strongest: {@code off} checks nothing, {@code default} leaves the application
     * to the system's setting (tagging stays off unless the user or a policy turns it on),
     * {@code async} reports a tag fault after the access and {@code sync} at it. On a
     * {@code <process>} the platform reads {@code default} as "not set": the process runs with the
     * application's mode.
     */
    private static final List<String> MEMTAG_MODES = List.of("off", "default", "async", "sync");

    private static final String MEMTAG_UNKNOWN = "must be exactly one of off, default, async or sync";

    private static final String MAIN = "android.intent.action.MAIN";
    private static final String LAUNCHER = "android.intent.category.LAUNCHER";
    private static final String INTERNET = "android.permission.INTERNET";
    private static final String ONE_LAUNCHER =
            "an intent-filter with " + MAIN + " and " + LAUNCHER + "; the app needs ";

    private static final String GRANTS =
            "it lets the app hand other apps access to the provider's data through a granted URI";
    private static final String LAUNCHER_FILTER_ONLY =
            "the launcher may have one intent-filter, with the action MAIN and the category"
                    + " LAUNCHER and nothing else; any other filter, action, category or data is an"
                    + " entry point other apps and web pages can start, and deep links are refused"
                    + " until a rule for them is designed";

    private MergedManifestRules() {}

    /** {@link #check(File, boolean, File, Set, List)} on the merged manifest alone. */
    static void check(
            File mergedManifest, boolean debuggable, File mergeReports, Set<String> appLaunchers) {
        check(mergedManifest, debuggable, mergeReports, appLaunchers, null);
    }

    /**
     * Fails when the merged manifest breaks a rule.
     *
     * @param mergedManifest the variant's merged {@code AndroidManifest.xml}
     * @param debuggable whether the variant is debuggable
     * @param mergeReports the folder of AGP's manifest merger reports, named in a hint
     * @param appLaunchers the launcher activities the app module's own manifests declare
     *     ({@link #declaredLaunchers})
     * @param appManifests the app module's own source manifests ({@code Sources.getManifests()}),
     *     or null to read the merged manifest alone
     * @throws GradleException with one line per broken rule
     */
    static void check(
            File mergedManifest,
            boolean debuggable,
            File mergeReports,
            Set<String> appLaunchers,
            List<File> appManifests) {
        List<String> problems =
                problems(mergedManifest, debuggable, mergeReports, appLaunchers, appManifests);
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
    }

    /**
     * The rules the merged manifest breaks.
     *
     * @param mergedManifest the variant's merged {@code AndroidManifest.xml}
     * @param debuggable whether the variant is debuggable ({@code Component.getDebuggable()})
     * @param mergeReports the folder of AGP's manifest merger reports, named in a hint
     * @param appLaunchers the launcher activities the app module's own manifests declare
     *     ({@link #declaredLaunchers})
     * @return one message per broken rule, sorted; empty when it meets every rule
     * @throws GradleException naming the file when it cannot be parsed
     */
    static List<String> problems(
            File mergedManifest, boolean debuggable, File mergeReports, Set<String> appLaunchers) {
        return problems(mergedManifest, debuggable, mergeReports, appLaunchers, null);
    }

    /**
     * The rules the merged manifest breaks, and, in a variant that is not debuggable, the one
     * the merged manifest cannot decide: the app module's own manifests must set
     * {@code memtagMode} themselves ({@link #checkMemtagMode}).
     *
     * @param mergedManifest the variant's merged {@code AndroidManifest.xml}
     * @param debuggable whether the variant is debuggable ({@code Component.getDebuggable()})
     * @param mergeReports the folder of AGP's manifest merger reports, named in a hint
     * @param appLaunchers the launcher activities the app module's own manifests declare
     *     ({@link #declaredLaunchers})
     * @param appManifests the app module's own source manifests ({@code Sources.getManifests()}),
     *     or null to read the merged manifest alone
     * @return one message per broken rule, sorted; empty when it meets every rule
     * @throws GradleException naming the file when it cannot be parsed
     */
    static List<String> problems(
            File mergedManifest,
            boolean debuggable,
            File mergeReports,
            Set<String> appLaunchers,
            List<File> appManifests) {
        Document document = SafeXml.parse(mergedManifest);
        List<String> problems = new ArrayList<>();
        String hint = reportHint(mergeReports);
        checkNamespaces(mergedManifest, document, hint, problems);
        NodeList applications = document.getDocumentElement().getElementsByTagName("application");
        if (applications.getLength() != 1) {
            String what =
                    applications.getLength() == 0
                            ? "the merged manifest has no application element"
                            : "the merged manifest has "
                                    + applications.getLength()
                                    + " application elements";
            problems.add(FailureMessage.of(mergedManifest, "application", what));
            return problems;
        }
        boolean internet = SafeXml.requestedPermissions(mergedManifest).contains(INTERNET);
        Element application = (Element) applications.item(0);
        checkApplication(mergedManifest, application, internet, problems);
        checkMemtagMode(
                mergedManifest, document, application, debuggable, hint, appManifests, problems);
        checkBuildFlags(
                mergedManifest, document.getDocumentElement(), application, debuggable, problems);
        List<Element> launchers = launcherActivities(document);
        if (launchers.size() == 1) {
            checkLauncher(mergedManifest, launchers.get(0), problems);
        } else {
            String what =
                    launchers.isEmpty()
                            ? "no activity has " + ONE_LAUNCHER + "one"
                            : launchers.size() + " activities have " + ONE_LAUNCHER + "exactly one";
            problems.add(FailureMessage.of(mergedManifest, "activity", what));
        }
        checkLauncherIsTheAppsOwn(mergedManifest, launchers, appLaunchers, hint, problems);
        checkExported(mergedManifest, document, launchers, hint, problems);
        checkLauncherAliases(mergedManifest, document, hint, problems);
        checkProviderGrants(mergedManifest, document, hint, problems);
        checkDirectBoot(mergedManifest, document, hint, problems);
        problems.sort(null);
        return problems;
    }

    /**
     * No element has an XML namespace. Every rule finds its elements by their plain tag name, so
     * an {@code <x:activity>}, {@code <x:uses-permission>}, {@code <x:provider>},
     * {@code <x:grant-uri-permission>}, {@code <x:intent-filter>} or {@code <x:application>} would
     * pass them all unseen, and AGP's later steps may still read it.
     */
    private static void checkNamespaces(
            File file, Document document, String hint, List<String> problems) {
        String problem = SafeXml.namespacedElementsProblem(file, document, hint);
        if (problem != null) {
            problems.add(problem);
        }
    }

    /**
     * Nothing runs, and no data is kept, before the user's first unlock after a restart: no
     * {@code directBootAware} on {@code <application>} (the default for every component) or on any
     * component, the launcher included, and no {@code defaultToDeviceProtectedStorage}. Each must
     * be absent or the literal {@code false}; any other value ({@code @bool/x}, {@code True}) is
     * refused.
     */
    private static void checkDirectBoot(
            File file, Document document, String hint, List<String> problems) {
        NodeList applications = document.getElementsByTagName("application");
        for (int index = 0; index < applications.getLength(); index++) {
            Element application = (Element) applications.item(index);
            if (isSetAndNotFalse(application, "directBootAware")) {
                problems.add(
                        applicationFailure(
                                file,
                                "directBootAware",
                                "must be absent or \"false\": it lets every component run before"
                                        + " the user's first unlock"));
            }
            if (isSetAndNotFalse(application, "defaultToDeviceProtectedStorage")) {
                problems.add(
                        applicationFailure(
                                file,
                                "defaultToDeviceProtectedStorage",
                                "must be absent or \"false\": it keeps the app's data in storage"
                                        + " that opens before the user's first unlock"));
            }
        }
        for (String tag : COMPONENT_TAGS) {
            for (Element component : components(document, tag)) {
                if (isSetAndNotFalse(component, "directBootAware")) {
                    problems.add(
                            FailureMessage.of(
                                    file,
                                    elementKey(component) + ".android:directBootAware",
                                    "must be absent or \"false\": a direct-boot-aware component"
                                            + " runs before the user's first unlock"
                                            + hint));
                }
            }
        }
    }

    private static boolean isSetAndNotFalse(Element element, String name) {
        String value = attribute(element, name);
        return value != null && !"false".equals(value);
    }

    /**
     * The launcher is the one the app module declares in its own manifests, so a library can
     * neither add the launcher nor replace it. An app module that declares none fails on its own;
     * the launcher-count rule covers more than one launcher.
     */
    private static void checkLauncherIsTheAppsOwn(
            File file,
            List<Element> launchers,
            Set<String> appLaunchers,
            String hint,
            List<String> problems) {
        if (appLaunchers.isEmpty()) {
            problems.add(
                    FailureMessage.of(
                            file,
                            "activity",
                            "the app module's own manifests declare no launcher activity; declare"
                                    + " it in the app module, not in a library"
                                    + hint));
        } else if (launchers.size() == 1
                && !appLaunchers.contains(attribute(launchers.get(0), "name"))) {
            problems.add(
                    FailureMessage.of(
                            file,
                            elementKey(launchers.get(0)) + ".android:name",
                            "is not the launcher activity the app module's own manifest declares;"
                                    + " a library cannot add or replace the launcher"
                                    + hint));
        }
    }

    /**
     * The launcher activities the app module's own source manifests declare (not its libraries'),
     * each name resolved against the namespace as the manifest merger resolves it: {@code .Main}
     * and {@code Main} become {@code <namespace>.Main}. A listed file that does not exist is
     * skipped: AGP lists a variant's source manifests whether or not each is present. A launcher
     * named by a placeholder ({@code ${applicationId}.Main}) is refused, since the manifest merger
     * resolves it and this method does not.
     *
     * @param sourceManifests the module's source manifests ({@code Sources.getManifests()})
     * @param namespace the module's namespace
     * @return the full class names
     * @throws GradleException naming a file that cannot be parsed, or one that names a launcher by
     *     a placeholder
     */
    static Set<String> declaredLaunchers(List<File> sourceManifests, String namespace) {
        Set<String> names = new HashSet<>();
        for (File file : sourceManifests) {
            if (!file.isFile()) {
                continue;
            }
            for (Element activity : launcherActivities(SafeXml.parse(file))) {
                String name = attribute(activity, "name");
                if (name != null && name.contains("${")) {
                    throw new GradleException(
                            FailureMessage.of(
                                    file,
                                    elementKey(activity) + ".android:name",
                                    "holds a manifest placeholder, which the plugin does not"
                                            + " resolve; write the launcher's full class name"));
                }
                if (name != null) {
                    names.add(
                            name.startsWith(".")
                                    ? namespace + name
                                    : name.contains(".") ? name : namespace + "." + name);
                }
            }
        }
        return names;
    }

    /**
     * The rules the {@code AndroidTest} APK's merged manifest breaks. That APK has no launcher and
     * no backup settings, and AGP makes it debuggable; it can still be installed on a test device,
     * so it exports no component, adds no launcher alias, grants no URI permission, shares no
     * user id, sends nothing unencrypted, keeps its native libraries in the APK and runs nothing
     * before the user's first unlock (the app's direct-boot rules). Its permissions
     * are checked against the app's list by the task.
     *
     * @param mergedManifest the test APK's merged {@code AndroidManifest.xml}
     * @param mergeReports the folder of AGP's manifest merger reports, named in a hint
     * @return one message per broken rule, sorted; empty when it meets every rule
     * @throws GradleException naming the file when it cannot be parsed
     */
    static List<String> testApkProblems(File mergedManifest, File mergeReports) {
        Document document = SafeXml.parse(mergedManifest);
        List<String> problems = new ArrayList<>();
        String hint = reportHint(mergeReports);
        checkNamespaces(mergedManifest, document, hint, problems);
        checkSharedUserId(mergedManifest, document.getDocumentElement(), problems);
        checkTestApkApplication(mergedManifest, document, problems);
        checkExported(mergedManifest, document, List.of(), hint, problems);
        checkLauncherAliases(mergedManifest, document, hint, problems);
        checkProviderGrants(mergedManifest, document, hint, problems);
        checkDirectBoot(mergedManifest, document, hint, problems);
        problems.sort(null);
        return problems;
    }

    /**
     * The test APK sends nothing unencrypted ({@code usesCleartextTraffic} absent or
     * {@code false}) and keeps its native libraries inside the APK ({@code extractNativeLibs} the
     * literal {@code false}, as for the app). AGP 9.5.1's own test manifest for the gallery sets
     * {@code extractNativeLibs="false"} and no {@code usesCleartextTraffic}, so both rules hold for
     * it.
     */
    private static void checkTestApkApplication(
            File file, Document document, List<String> problems) {
        for (Element application : components(document, "application")) {
            if (isSetAndNotFalse(application, "usesCleartextTraffic")) {
                problems.add(
                        applicationFailure(
                                file,
                                "usesCleartextTraffic",
                                "must be \"false\" or absent: the app sends nothing unencrypted"));
            }
            checkExtractNativeLibs(file, application, problems);
        }
    }

    /**
     * {@code extractNativeLibs} is the literal {@code false}: an absent attribute means
     * {@code true}, and AGP writes the attribute itself at the app's minimum SDK unless legacy
     * packaging is on. Used for the app and for the test APK.
     */
    private static void checkExtractNativeLibs(
            File file, Element application, List<String> problems) {
        if (!"false".equals(attribute(application, "extractNativeLibs"))) {
            problems.add(
                    applicationFailure(
                            file,
                            "extractNativeLibs",
                            "must be \"false\": the native libraries stay inside the APK, mapped,"
                                    + " not copied to disk; remove"
                                    + " packaging.jniLibs.useLegacyPackaging"));
        }
    }

    private static void checkApplication(
            File file, Element application, boolean internet, List<String> problems) {
        if (!"false".equals(attribute(application, "allowBackup"))) {
            problems.add(
                    applicationFailure(
                            file,
                            "allowBackup",
                            "must be \"false\": a backup copies the app's data off the device"));
        }
        if (attribute(application, "dataExtractionRules") == null) {
            problems.add(
                    applicationFailure(
                            file,
                            "dataExtractionRules",
                            "is missing; it names the rules that keep the app's data out of cloud"
                                    + " backups and device transfers"));
        }
        String cleartext = attribute(application, "usesCleartextTraffic");
        // Fails closed: "@bool/x", "True" or " true" may all mean true.
        if (cleartext != null && !"false".equals(cleartext)) {
            problems.add(
                    applicationFailure(
                            file,
                            "usesCleartextTraffic",
                            "must be \"false\" or absent: the app sends nothing unencrypted"));
        } else if (internet && !"false".equals(cleartext)) {
            problems.add(
                    applicationFailure(
                            file,
                            "usesCleartextTraffic",
                            "must be \"false\" in an app that requests " + INTERNET));
        }
        checkExtractNativeLibs(file, application, problems);
        if (internet && attribute(application, "networkSecurityConfig") == null) {
            problems.add(
                    applicationFailure(
                            file,
                            "networkSecurityConfig",
                            "is missing; an app that requests "
                                    + INTERNET
                                    + " names its network security config"));
        }
    }

    /**
     * A release variant names its memory tagging mode: {@code memtagMode} on {@code <application>}
     * is one of {@link #MEMTAG_MODES}, {@code off} included, so an app may turn the protection
     * off but not by forgetting it. The manifest merger copies a library's value in when the
     * app's own manifests set none, so the app module's own manifests must set it too: the
     * merged manifest cannot tell the app's choice from a library's. A debuggable variant may
     * leave it out. A value that is set must be an exact name in every variant: a resource, a
     * placeholder or another case may mean anything to the platform; the own manifests may use a
     * placeholder, which the merged manifest resolves. A {@code <process>} may name a mode of its
     * own; it may not be weaker than the application's, so a process cannot lower the tagging
     * behind the app's choice. A process with no {@code memtagMode}, or with {@code default},
     * runs with the application's.
     */
    private static void checkMemtagMode(
            File file,
            Document document,
            Element application,
            boolean debuggable,
            String hint,
            List<File> appManifests,
            List<String> problems) {
        String mode = attribute(application, "memtagMode");
        int applicationStrength = mode == null ? -1 : MEMTAG_MODES.indexOf(mode);
        if (mode == null && !debuggable) {
            problems.add(
                    applicationFailure(
                            file,
                            "memtagMode",
                            "is missing; a release build names its memory tagging mode: off,"
                                    + " default, async or sync (off is allowed, forgetting it is"
                                    + " not)"));
        } else if (mode != null && applicationStrength < 0) {
            problems.add(applicationFailure(file, "memtagMode", MEMTAG_UNKNOWN));
        }
        // With none in the merged manifest the line above already says so.
        if (mode != null && !debuggable && appManifests != null && !setsMemtagMode(appManifests)) {
            problems.add(
                    FailureMessage.of(
                            firstExisting(appManifests, file),
                            "application.android:memtagMode",
                            "is not set in the app module's own manifests; a library's value is"
                                    + " merged in when the app sets none, so a release build needs"
                                    + " the app to name its memory tagging mode itself: off,"
                                    + " default, async or sync, or a placeholder that resolves to"
                                    + " one"));
        }
        checkProcessMemtagModes(file, document, applicationStrength, hint, problems);
    }

    private static void checkProcessMemtagModes(
            File file,
            Document document,
            int applicationStrength,
            String hint,
            List<String> problems) {
        for (Element process : components(document, "process")) {
            String value = attribute(process, "memtagMode");
            if (value == null || "default".equals(value)) {
                continue;
            }
            int strength = MEMTAG_MODES.indexOf(value);
            String what = null;
            if (strength < 0) {
                what = MEMTAG_UNKNOWN;
            } else if (strength < applicationStrength) {
                what =
                        "must not be weaker than the application's memtagMode, from weakest to"
                                + " strongest off, default, async, sync: a process with less"
                                + " tagging than the app is a gap in it";
            }
            // One line however many processes break it: the key names no process.
            String message =
                    what == null
                            ? null
                            : FailureMessage.of(file, "process.android:memtagMode", what + hint);
            if (message != null && !problems.contains(message)) {
                problems.add(message);
            }
        }
    }

    /** Whether any of the own manifests that exist sets {@code memtagMode} on its application. */
    private static boolean setsMemtagMode(List<File> appManifests) {
        for (File manifest : appManifests) {
            if (!manifest.isFile()) {
                continue;
            }
            NodeList applications = SafeXml.parse(manifest).getElementsByTagName("application");
            for (int index = 0; index < applications.getLength(); index++) {
                if (attribute((Element) applications.item(index), "memtagMode") != null) {
                    return true;
                }
            }
        }
        return false;
    }

    /** The first of the own manifests that exists, the one a failure names; else {@code other}. */
    private static File firstExisting(List<File> appManifests, File other) {
        for (File manifest : appManifests) {
            if (manifest.isFile()) {
                return manifest;
            }
        }
        return other;
    }

    /**
     * The flags a build or a library can set that make a shipped app easier to inspect or share:
     * {@code debuggable} in a variant that is not debuggable, and a shared user id. AGP writes
     * {@code debuggable="true"} into a debuggable variant's manifest itself. {@code testOnly} is
     * not checked: AGP writes {@code testOnly="true"} itself when the build is given
     * {@code -Pandroid.injected.testOnly=true}, the property an IDE passes when it deploys.
     */
    private static void checkBuildFlags(
            File file,
            Element manifest,
            Element application,
            boolean debuggable,
            List<String> problems) {
        String debuggableFlag = attribute(application, "debuggable");
        if (!debuggable && debuggableFlag != null && !"false".equals(debuggableFlag)) {
            problems.add(
                    applicationFailure(
                            file,
                            "debuggable",
                            "must be absent or \"false\" in a variant that is not debuggable"));
        }
        checkSharedUserId(file, manifest, problems);
    }

    private static void checkSharedUserId(File file, Element manifest, List<String> problems) {
        if (attribute(manifest, "sharedUserId") != null) {
            problems.add(
                    FailureMessage.of(
                            file,
                            "manifest.android:sharedUserId",
                            "must be absent: it shares the app's data with other apps signed with"
                                    + " the same key"));
        }
    }

    private static void checkLauncher(File file, Element launcher, List<String> problems) {
        if (!"false".equals(attribute(launcher, "hardwareAccelerated"))) {
            problems.add(
                    FailureMessage.of(
                            file,
                            elementKey(launcher) + ".android:hardwareAccelerated",
                            "must be \"false\": the host draws into the window's surface itself"));
        }
        if (!hasOnlyTheLauncherFilter(launcher)) {
            problems.add(
                    FailureMessage.of(
                            file, elementKey(launcher) + ".intent-filter", LAUNCHER_FILTER_ONLY));
        }
        String configChanges = attribute(launcher, "configChanges");
        // A HashSet, not Set.of: a flag written twice is legal and Set.of throws on it.
        Set<String> present =
                new HashSet<>(
                        List.of(
                                configChanges == null
                                        ? new String[0]
                                        : configChanges.split("\\|")));
        List<String> missing =
                HOST_CONFIG_CHANGES.stream().filter(name -> !present.contains(name)).toList();
        if (!missing.isEmpty()) {
            problems.add(
                    FailureMessage.of(
                            file,
                            elementKey(launcher) + ".android:configChanges",
                            "lacks "
                                    + String.join(", ", missing)
                                    + "; the host needs orientation, screenSize, smallestScreenSize"
                                    + " and screenLayout"));
        }
    }

    /**
     * Every component but the launcher candidates is not exported. It fails closed: an
     * {@code exported} that is present and not the text {@code false} is refused ({@code @bool/x},
     * {@code True}), and so is a missing one on a component with an intent-filter, which is
     * exported when the app's target SDK is below 31. The launcher candidates are left to the
     * launcher rule, which fails when there is not exactly one.
     */
    private static void checkExported(
            File file,
            Document document,
            List<Element> launchers,
            String hint,
            List<String> problems) {
        for (String tag : COMPONENT_TAGS) {
            for (Element component : components(document, tag)) {
                if (launchers.contains(component) || isLauncherAlias(component)) {
                    continue;
                }
                String exported = attribute(component, "exported");
                String what = null;
                if (exported != null && !"false".equals(exported)) {
                    what = "must be \"false\": only the launcher activity is exported";
                } else if (exported == null && !children(component, "intent-filter").isEmpty()) {
                    what =
                            "is missing on a component with an intent-filter, which exports it"
                                    + " when the target SDK is below 31; set it to \"false\"";
                } else if (exported == null && "provider".equals(tag)) {
                    // Closes the old default without reading the target SDK.
                    what =
                            "is missing on a provider, which exports it when the target SDK is 16"
                                    + " or lower; set it to \"false\"";
                }
                if (what != null) {
                    problems.add(
                            FailureMessage.of(
                                    file,
                                    elementKey(component) + ".android:exported",
                                    what + hint));
                }
            }
        }
    }

    /**
     * No provider lets the app hand out access to its data: {@code grantUriPermissions} absent or
     * {@code false}, and no {@code <grant-uri-permission>} child. A grant reaches other apps even
     * from a provider that is not exported.
     */
    private static void checkProviderGrants(
            File file, Document document, String hint, List<String> problems) {
        for (Element provider : components(document, "provider")) {
            String grants = attribute(provider, "grantUriPermissions");
            if (grants != null && !"false".equals(grants)) {
                problems.add(
                        FailureMessage.of(
                                file,
                                elementKey(provider) + ".android:grantUriPermissions",
                                "must be absent or \"false\": " + GRANTS + hint));
            }
            if (!children(provider, "grant-uri-permission").isEmpty()) {
                problems.add(
                        FailureMessage.of(
                                file,
                                elementKey(provider) + ".grant-uri-permission",
                                "must be absent: " + GRANTS + hint));
            }
        }
    }

    /**
     * Whether the launcher's one intent-filter holds the action MAIN and the category LAUNCHER and
     * nothing else. Any other filter, action, category or {@code <data>} is a further entry point
     * (a deep link) that other apps and web pages can start.
     */
    private static boolean hasOnlyTheLauncherFilter(Element launcher) {
        List<Element> filters = children(launcher, "intent-filter");
        if (filters.size() != 1) {
            return false;
        }
        for (Node node = filters.get(0).getFirstChild();
                node != null;
                node = node.getNextSibling()) {
            if (node instanceof Element element) {
                String name = attribute(element, "name");
                boolean main = "action".equals(element.getTagName()) && MAIN.equals(name);
                boolean launcherCategory =
                        "category".equals(element.getTagName()) && LAUNCHER.equals(name);
                if (!main && !launcherCategory) {
                    return false;
                }
            }
        }
        return true;
    }

    /**
     * An {@code <activity-alias>} with MAIN and LAUNCHER in one intent-filter adds a second
     * launcher entry beside the app's own launcher activity, whatever activity it targets; it is
     * refused as that, not by the exported rule.
     */
    private static void checkLauncherAliases(
            File file, Document document, String hint, List<String> problems) {
        for (Element alias : components(document, "activity-alias")) {
            if (isLauncherAlias(alias)) {
                problems.add(
                        FailureMessage.of(
                                file,
                                elementKey(alias) + ".intent-filter",
                                "holds MAIN and LAUNCHER: the alias is a second launcher beside the"
                                        + " app's own launcher activity; remove the filter or the"
                                        + " alias"
                                        + hint));
            }
        }
    }

    private static boolean isLauncherAlias(Element component) {
        return component.getTagName().equals("activity-alias") && hasLauncherFilter(component);
    }

    /**
     * The {@code tag} elements at any depth, except those whose parent is {@code <queries>}: there
     * a {@code <provider>} names another app's provider the app may see, not a component of its
     * own.
     */
    private static List<Element> components(Document document, String tag) {
        List<Element> found = new ArrayList<>();
        NodeList nodes = document.getElementsByTagName(tag);
        for (int index = 0; index < nodes.getLength(); index++) {
            Element element = (Element) nodes.item(index);
            if (!(element.getParentNode() instanceof Element parent
                    && parent.getTagName().equals("queries"))) {
                found.add(element);
            }
        }
        return found;
    }

    /** The {@code <activity>} elements with MAIN and LAUNCHER in one intent-filter. */
    private static List<Element> launcherActivities(Document document) {
        List<Element> launchers = new ArrayList<>();
        for (Element activity : components(document, "activity")) {
            if (hasLauncherFilter(activity)) {
                launchers.add(activity);
            }
        }
        return launchers;
    }

    private static boolean hasLauncherFilter(Element component) {
        for (Element filter : children(component, "intent-filter")) {
            if (hasNamedChild(filter, "action", MAIN)
                    && hasNamedChild(filter, "category", LAUNCHER)) {
                return true;
            }
        }
        return false;
    }

    private static boolean hasNamedChild(Element parent, String tag, String name) {
        return children(parent, tag).stream()
                .anyMatch(child -> name.equals(attribute(child, "name")));
    }

    private static List<Element> children(Element parent, String tag) {
        List<Element> found = new ArrayList<>();
        for (Node node = parent.getFirstChild(); node != null; node = node.getNextSibling()) {
            if (node instanceof Element element && tag.equals(element.getTagName())) {
                found.add(element);
            }
        }
        return found;
    }

    /** {@code tag[android:name]}, the name cut by {@link #shownName}. */
    private static String elementKey(Element element) {
        String name = attribute(element, "name");
        return element.getTagName() + "[" + (name == null ? "" : shownName(name)) + "]";
    }

    /**
     * A name from a merged manifest (a component's class, a permission) as a failure's key shows
     * it: cut to {@link #MAX_NAME_SHOWN} UTF-16 units by {@link FailureMessage#cut}, ending in
     * {@code ...} when cut. {@link FailureMessage} escapes it.
     *
     * @param name the name
     * @return the name to show
     */
    static String shownName(String name) {
        return name.length() > MAX_NAME_SHOWN
                ? FailureMessage.cut(name, MAX_NAME_SHOWN) + "..."
                : name;
    }

    /**
     * The hint added to a failure about an element a library may have declared. AGP writes one
     * report per variant into this folder (for the debug variant,
     * {@code manifest-merger-debug-report.txt}), naming the manifest each element and attribute
     * came from.
     *
     * @param mergeReports the folder, {@code build/outputs/logs} of the app module
     * @return the hint, starting with {@code "; "}
     */
    static String reportHint(File mergeReports) {
        return "; the merge report in "
                + FailureMessage.printable(mergeReports.getPath())
                + " names the manifest that declared it";
    }

    private static String applicationFailure(File file, String attribute, String what) {
        return FailureMessage.of(file, "application.android:" + attribute, what);
    }

    /** The {@code android:} attribute's value, or null when the element does not have it. */
    private static String attribute(Element element, String name) {
        return element.hasAttributeNS(SafeXml.ANDROID_NAMESPACE, name)
                ? element.getAttributeNS(SafeXml.ANDROID_NAMESPACE, name)
                : null;
    }
}
