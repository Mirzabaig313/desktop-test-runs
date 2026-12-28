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
 * The rules for a merged Android manifest, after every library had its say:
 * - one launcher activity, declared by the app itself and set up as the host needs it;
 * - no other exported component or entry point, and no access to a provider's data through URIs;
 * - no backup, no clear text, and a network security config with {@code INTERNET};
 * - nothing that runs or stores data before the first unlock;
 * - no debug flag and a chosen memory tagging mode in a release build.
 *
 * <p>Elements with an XML namespace are refused, since the rules look for plain tag names.
 */
final class MergedManifestRules {
    /** Longer component names are cut in a message. */
    static final int MAX_NAME_SHOWN = 200;

    private static final List<String> COMPONENT_TAGS =
            List.of("activity", "activity-alias", "service", "receiver", "provider");

    /** What {@code HostActivity} needs. The host's {@code ManifestCheck} has the same list. */
    private static final List<String> HOST_CONFIG_CHANGES =
            List.of("orientation", "screenSize", "smallestScreenSize", "screenLayout");

    /**
     * From weakest to strongest. {@code off} checks nothing. {@code default} leaves it to the
     * system, where it is usually off. {@code async} reports a fault after the access and {@code
     * sync} at it. On a {@code <process>} {@code default} means the application's mode.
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

    static void check(
            File mergedManifest, boolean debuggable, File mergeReports, Set<String> appLaunchers) {
        check(mergedManifest, debuggable, mergeReports, appLaunchers, null);
    }

    /**
     * Fails when the merged manifest breaks a rule. For the parameters see {@link #problems(File,
     * boolean, File, Set, List)}.
     *
     * @throws GradleException with one line for each broken rule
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

    static List<String> problems(
            File mergedManifest, boolean debuggable, File mergeReports, Set<String> appLaunchers) {
        return problems(mergedManifest, debuggable, mergeReports, appLaunchers, null);
    }

    /**
     * One message for each rule that the merged manifest breaks, sorted.
     *
     * @param mergedManifest the variant's merged {@code AndroidManifest.xml}
     * @param debuggable whether the variant is debuggable
     * @param mergeReports the folder of the merger's reports, named in a hint
     * @param appLaunchers the app's own launchers ({@link #declaredLaunchers})
     * @param appManifests the app module's own manifests, which must choose the memory tagging
     *     mode, or null to leave that out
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

    private static void checkNamespaces(
            File file, Document document, String hint, List<String> problems) {
        String problem = SafeXml.namespacedElementsProblem(file, document, hint);
        if (problem != null) {
            problems.add(problem);
        }
    }

    /** {@code directBootAware} on the application is the default for each component. */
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

    /** A library can neither add the launcher nor replace it. */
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
     * The launcher activities that the app module's own manifests declare, by full class name.
     *
     * @param sourceManifests the module's manifests, of which some may not exist
     * @param namespace the module's namespace, which completes a short name
     * @throws GradleException for a file that cannot be parsed, or a launcher named with a
     *     placeholder, which only the manifest merger could resolve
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
     * The rules for the AndroidTest APK, which can be installed on a phone as well. It has no
     * launcher and no backup settings, and it is always debuggable.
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
     * A missing attribute means {@code true}. The Android plugin sets it to {@code false} unless
     * legacy packaging is on.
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
        // "@bool/x", "True" or " true" could mean true as well.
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
     * A release build has to name its memory tagging mode, even if that is {@code off}. The merged
     * manifest does not tell whether a value came from a library, so the app's own manifests must
     * set one too. A {@code <process>} may not have a weaker mode than the application.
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
        // Without one in the merged manifest, the message above says it already.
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
            // One line for all processes, since the key names none.
            String message =
                    what == null
                            ? null
                            : FailureMessage.of(file, "process.android:memtagMode", what + hint);
            if (message != null && !problems.contains(message)) {
                problems.add(message);
            }
        }
    }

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

    /** For a failure to name. */
    private static File firstExisting(List<File> appManifests, File other) {
        for (File manifest : appManifests) {
            if (manifest.isFile()) {
                return manifest;
            }
        }
        return other;
    }

    /**
     * {@code testOnly} is not checked, since IDEs have the Android plugin set it when they deploy.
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
        // A flag may be repeated, which Set.of refuses.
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
     * Refuses any {@code exported} but the text {@code false}. A missing one is refused too where
     * an old target SDK exports the component. Launchers have rules of their own.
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
                    // Without a look at the target SDK.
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

    /** A granted URI reaches other apps even from a provider that is not exported. */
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
     * Any further filter, action, category or {@code <data>} is an entry point for other apps and
     * web pages, such as a deep link.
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

    /** Such an alias is a second launcher, whatever activity it targets. */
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
     * The elements at any depth, but not those in {@code <queries>}, which name other apps'
     * components.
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

    private static String elementKey(Element element) {
        String name = attribute(element, "name");
        return element.getTagName() + "[" + (name == null ? "" : shownName(name)) + "]";
    }

    /** A name as a message shows it. */
    static String shownName(String name) {
        return name.length() > MAX_NAME_SHOWN
                ? FailureMessage.cut(name, MAX_NAME_SHOWN) + "..."
                : name;
    }

    /** Points to the merger's report, which names the manifest that each element came from. */
    static String reportHint(File mergeReports) {
        return "; the merge report in "
                + FailureMessage.printable(mergeReports.getPath())
                + " names the manifest that declared it";
    }

    private static String applicationFailure(File file, String attribute, String what) {
        return FailureMessage.of(file, "application.android:" + attribute, what);
    }

    /** The {@code android:} attribute's value, or null. */
    private static String attribute(Element element, String name) {
        return element.hasAttributeNS(SafeXml.ANDROID_NAMESPACE, name)
                ? element.getAttributeNS(SafeXml.ANDROID_NAMESPACE, name)
                : null;
    }
}
