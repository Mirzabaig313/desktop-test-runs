package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.SortedSet;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import javax.xml.XMLConstants;
import org.w3c.dom.Attr;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NamedNodeMap;
import org.w3c.dom.Node;
import org.w3c.dom.NodeList;

/**
 * The rules for a variant's network security config. Once the manifest names one, Android ignores
 * {@code android:usesCleartextTraffic}, so the config itself must keep clear text and the user's
 * own CAs out:
 *
 * <ul>
 * <li>{@code cleartextTrafficPermitted} is absent or {@code false} everywhere.
 * <li>{@code certificates} names {@code system} or a bundled {@code @raw/<name>}. {@code user} is
 * allowed only in the {@code debug-overrides} of a debuggable variant whose app manifest has {@link
 * #USER_CA_IN_DEBUG}.
 * <li>No element has an XML namespace, and no {@code values} file aliases the config to another
 * resource.
 * <li>The target SDK is at least {@link #MIN_TARGET_SDK}, from where Android's defaults are safe.
 * </ul>
 *
 * <p>Attributes count in any namespace. A failure names the file and the element, but no domain or
 * certificate.
 */
final class NetworkConfigRules {
    /**
     * Allows user CAs in a debuggable variant. No marker in the Rust library goes with it, unlike a
     * {@link SecurityOptOut}.
     */
    static final String USER_CA_IN_DEBUG = SecurityOptOut.KEY_PREFIX + "user-ca-in-debug";

    /** The root element, and the key of a failure about the whole file. */
    static final String ROOT = "network-security-config";

    private static final String APPLICATION_KEY = "application.android:";

    private static final String CONFIG_NAME = "networkSecurityConfig";

    /** The key of a failure about the reference to the config. */
    static final String CONFIG_ATTRIBUTE = APPLICATION_KEY + CONFIG_NAME;

    /** The name becomes part of a path, so nothing but a plain resource name passes. */
    private static final Pattern XML_REFERENCE = Pattern.compile("@xml/([a-z][a-z0-9_]*)");

    /** Below 28 clear text is allowed by default, and below 24 the user's CAs are trusted. */
    static final int MIN_TARGET_SDK = 28;

    private static final String BASE_CONFIG = "base-config";
    private static final String DOMAIN_CONFIG = "domain-config";
    private static final String DEBUG_OVERRIDES = "debug-overrides";
    private static final String CERTIFICATES = "certificates";
    private static final String CLEARTEXT = "cleartextTrafficPermitted";

    private static final String USER_CA =
            "trusts the CAs the phone's user or a device policy installs, which can then read the"
                    + " app's traffic";

    private NetworkConfigRules() {}

    /**
     * One message for each rule that the variant's config breaks. Empty when the manifest names
     * none.
     *
     * @param mergedManifest the variant's final merged {@code AndroidManifest.xml}
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @param debuggable whether the variant is debuggable
     * @param userCaInDebug whether the app's manifest has {@link #USER_CA_IN_DEBUG}
     * @throws org.gradle.api.GradleException for a file that is too large or cannot be parsed
     */
    static List<String> variantProblems(
            File mergedManifest,
            List<File> appFolders,
            Collection<File> libraryFolders,
            boolean debuggable,
            boolean userCaInDebug) {
        Document manifest = SafeXml.parse(mergedManifest);
        List<String> problems = new ArrayList<>();
        checkTargetSdk(mergedManifest, manifest, problems);
        List<File> files =
                shippedFiles(
                        mergedManifest,
                        manifest,
                        CONFIG_NAME,
                        "network security config",
                        appFolders,
                        libraryFolders,
                        problems);
        for (File file : files) {
            problems.addAll(problems(file, debuggable, userCaInDebug));
        }
        return problems;
    }

    /**
     * The files that the variant ships for the XML resource in one attribute of {@code
     * <application>}.
     *
     * @param mergedManifest the variant's final merged manifest, for the messages
     * @param manifest its parsed form
     * @param attribute the attribute's name, without {@code android:}
     * @param what what the resource is, for the messages
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @param problems receives a message for a bad name, a missing file and an alias
     */
    static List<File> shippedFiles(
            File mergedManifest,
            Document manifest,
            String attribute,
            String what,
            List<File> appFolders,
            Collection<File> libraryFolders,
            List<String> problems) {
        List<File> shipped = new ArrayList<>();
        for (String name : resourceNames(mergedManifest, manifest, attribute, problems)) {
            List<File> folders = new ArrayList<>(appFolders);
            folders.addAll(libraryFolders);
            for (File folder : folders) {
                checkAliases(folder, name, what, problems);
            }
            List<File> files = configFiles(name, appFolders, libraryFolders);
            if (files.isEmpty()) {
                problems.add(
                        FailureMessage.of(
                                mergedManifest,
                                APPLICATION_KEY + attribute,
                                "names an XML resource that no xml folder of the app's or its"
                                        + " libraries' resources holds"));
            }
            shipped.addAll(files);
        }
        return shipped;
    }

    private static SortedSet<String> resourceNames(
            File mergedManifest, Document manifest, String attribute, List<String> problems) {
        SortedSet<String> names = new TreeSet<>();
        NodeList applications = manifest.getElementsByTagName("application");
        for (int index = 0; index < applications.getLength(); index++) {
            Element application = (Element) applications.item(index);
            if (!application.hasAttributeNS(SafeXml.ANDROID_NAMESPACE, attribute)) {
                continue;
            }
            Matcher reference =
                    XML_REFERENCE.matcher(
                            application.getAttributeNS(SafeXml.ANDROID_NAMESPACE, attribute));
            if (reference.matches()) {
                names.add(reference.group(1));
            } else {
                problems.add(
                        FailureMessage.of(
                                mergedManifest,
                                APPLICATION_KEY + attribute,
                                "must name an XML resource as @xml/<name>, the name a lower-case"
                                        + " letter followed by lower-case letters, digits or"
                                        + " underscores"));
            }
        }
        return names;
    }

    /**
     * Reads the target SDK as Android does: without a {@code targetSdkVersion} the {@code
     * minSdkVersion} counts, and without both 1. The name of a preview SDK is refused.
     */
    private static void checkTargetSdk(
            File mergedManifest, Document manifest, List<String> problems) {
        String target = "1";
        NodeList usesSdk = manifest.getElementsByTagName("uses-sdk");
        if (usesSdk.getLength() > 0) {
            Element element = (Element) usesSdk.item(0);
            if (element.hasAttributeNS(SafeXml.ANDROID_NAMESPACE, "targetSdkVersion")) {
                target = element.getAttributeNS(SafeXml.ANDROID_NAMESPACE, "targetSdkVersion");
            } else if (element.hasAttributeNS(SafeXml.ANDROID_NAMESPACE, "minSdkVersion")) {
                target = element.getAttributeNS(SafeXml.ANDROID_NAMESPACE, "minSdkVersion");
            }
        }
        if (!target.matches("[0-9]{1,4}") || Integer.parseInt(target) < MIN_TARGET_SDK) {
            problems.add(
                    FailureMessage.of(
                            mergedManifest,
                            "uses-sdk.android:targetSdkVersion",
                            "must be a whole number of " + MIN_TARGET_SDK + " or more (absent, the"
                                    + " min SDK counts, and absent too, 1): below "
                                    + MIN_TARGET_SDK
                                    + " the platform allows clear text where a network config"
                                    + " leaves it out, and below 24 it trusts user-installed"
                                    + " CAs"));
        }
    }

    /**
     * Refuses a {@code values} entry that points the config's name to another resource, since that
     * one would ship and not the file that was checked.
     */
    private static void checkAliases(
            File resourceFolder, String name, String what, List<String> problems) {
        for (File file : valuesFiles(resourceFolder)) {
            Document document = SafeXml.parse(file, "resources");
            NodeList elements = document.getElementsByTagName("*");
            for (int index = 0; index < elements.getLength(); index++) {
                Element element = (Element) elements.item(index);
                String tag = element.getLocalName();
                boolean xmlItem =
                        tag.equals("xml")
                                || (tag.equals("item") && values(element, "type").contains("xml"));
                if (xmlItem && values(element, "name").contains(name)) {
                    add(
                            problems,
                            FailureMessage.of(
                                    file,
                                    "item[type=xml]",
                                    "aliases the "
                                            + what
                                            + " to another resource, which the check does not"
                                            + " read; keep the file in an xml folder under its"
                                            + " own name"));
                }
            }
        }
    }

    private static List<File> valuesFiles(File resourceFolder) {
        List<File> files = new ArrayList<>();
        for (File folder : sortedChildren(resourceFolder)) {
            String folderName = folder.getName();
            if (folderName.equals("values") || folderName.startsWith("values-")) {
                for (File file : sortedChildren(folder)) {
                    if (file.getName().endsWith(".xml") && file.isFile()) {
                        files.add(file);
                    }
                }
            }
        }
        return files;
    }

    private static List<File> sortedChildren(File folder) {
        File[] children = folder.listFiles();
        if (children == null) {
            return List.of();
        }
        // listFiles has no fixed order.
        Arrays.sort(children);
        return List.of(children);
    }

    /**
     * The files for {@code xml/<name>} that the variant ships. Android picks among {@code xml},
     * {@code xml-v31} and so on at run time, so each folder counts. For each, the app's first file
     * wins. When the app has none, the files of all libraries are returned, since it is not decided
     * here which one wins.
     *
     * @param name the resource name
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     */
    static List<File> configFiles(
            String name, List<File> appFolders, Collection<File> libraryFolders) {
        Map<String, File> chosen = new TreeMap<>();
        for (File folder : appFolders) {
            for (File file : xmlFiles(folder, name)) {
                chosen.putIfAbsent(file.getParentFile().getName(), file);
            }
        }
        List<File> files = new ArrayList<>(chosen.values());
        for (File folder : libraryFolders) {
            for (File file : xmlFiles(folder, name)) {
                if (!chosen.containsKey(file.getParentFile().getName())) {
                    files.add(file);
                }
            }
        }
        return files;
    }

    private static List<File> xmlFiles(File resourceFolder, String name) {
        List<File> files = new ArrayList<>();
        for (File child : sortedChildren(resourceFolder)) {
            String folder = child.getName();
            File file = new File(child, name + ".xml");
            if ((folder.equals("xml") || folder.startsWith("xml-")) && file.isFile()) {
                files.add(file);
            }
        }
        return files;
    }

    /**
     * One message for each rule that a config file breaks.
     *
     * @param config the file
     * @param debuggable whether the variant is debuggable
     * @param userCaInDebug whether the app's manifest has {@link #USER_CA_IN_DEBUG}
     * @throws org.gradle.api.GradleException when the file is too large or cannot be parsed
     */
    static List<String> problems(File config, boolean debuggable, boolean userCaInDebug) {
        Document document = SafeXml.parse(config, ROOT);
        List<String> problems = new ArrayList<>();
        String namespaced = SafeXml.namespacedElementsProblem(config, document, "");
        if (namespaced != null) {
            problems.add(namespaced);
        }
        if (!ROOT.equals(document.getDocumentElement().getTagName())) {
            problems.add(
                    FailureMessage.of(
                            config,
                            ROOT,
                            "is not the root element, so the file is not a network security"
                                    + " config"));
            return problems;
        }
        List<Element> domainConfigs = elements(document, DOMAIN_CONFIG);
        List<Element> configs = new ArrayList<>(elements(document, BASE_CONFIG));
        configs.addAll(domainConfigs);
        for (Element element : configs) {
            for (String value : values(element, CLEARTEXT)) {
                if (!"false".equals(value)) {
                    add(
                            problems,
                            FailureMessage.of(
                                    config,
                                    containerKey(element, domainConfigs) + "." + CLEARTEXT,
                                    "must be absent or \"false\": the app sends nothing"
                                            + " unencrypted"));
                }
            }
        }
        for (Element certificates : elements(document, CERTIFICATES)) {
            checkCertificates(
                    config, certificates, domainConfigs, debuggable, userCaInDebug, problems);
        }
        return problems;
    }

    private static void checkCertificates(
            File config,
            Element certificates,
            List<Element> domainConfigs,
            boolean debuggable,
            boolean userCaInDebug,
            List<String> problems) {
        Element container = container(certificates);
        String key = path(certificates, container, domainConfigs) + ".src";
        List<String> sources = values(certificates, "src");
        if (sources.isEmpty()) {
            add(
                    problems,
                    FailureMessage.of(
                            config,
                            key,
                            "is missing; name system or a bundled certificate as @raw/<name>"));
        }
        boolean inDebugOverrides =
                container != null && DEBUG_OVERRIDES.equals(container.getTagName());
        for (String source : sources) {
            String what = null;
            if (source.equals("system") || source.startsWith("@raw/")) {
                continue;
            } else if (!source.equals("user")) {
                what = "must be system or a bundled certificate as @raw/<name>";
            } else if (!inDebugOverrides) {
                what =
                        USER_CA
                                + "; trust system, or bundle the certificate as @raw/<name> in a"
                                + " domain-config";
            } else if (!debuggable) {
                what =
                        USER_CA
                                + "; a variant that is not debuggable trusts no user CA, in"
                                + " debug-overrides either; keep that block in a config only"
                                + " debug builds use, such as src/debug/res/xml";
            } else if (!userCaInDebug) {
                what =
                        USER_CA
                                + " in a debuggable build; set "
                                + USER_CA_IN_DEBUG
                                + " = <reason> in the app's manifest to allow it";
            }
            if (what != null) {
                add(problems, FailureMessage.of(config, key, what));
            }
        }
    }

    /**
     * The nearest base-config, domain-config or debug-overrides around {@code element}, or null.
     */
    private static Element container(Element element) {
        for (Node node = element.getParentNode();
                node instanceof Element parent;
                node = parent.getParentNode()) {
            String tag = parent.getTagName();
            if (tag.equals(BASE_CONFIG)
                    || tag.equals(DOMAIN_CONFIG)
                    || tag.equals(DEBUG_OVERRIDES)) {
                return parent;
            }
        }
        return null;
    }

    /**
     * The tags from the container down to the element, such as {@code
     * base-config/trust-anchors/certificates}.
     */
    private static String path(Element element, Element container, List<Element> domainConfigs) {
        StringBuilder path = new StringBuilder(element.getTagName());
        Node node = element.getParentNode();
        // The root element is left out.
        while (node instanceof Element parent
                && parent != container
                && parent.getParentNode() instanceof Element) {
            path.insert(0, parent.getTagName() + "/");
            node = parent.getParentNode();
        }
        if (container != null) {
            path.insert(0, containerKey(container, domainConfigs) + "/");
        }
        return path.toString();
    }

    /**
     * The container's tag. A {@code domain-config} is counted from 1, as in {@code
     * domain-config[2]}, since its domain must not be shown.
     */
    private static String containerKey(Element container, List<Element> domainConfigs) {
        String tag = container.getTagName();
        return tag.equals(DOMAIN_CONFIG)
                ? tag + "[" + (domainConfigs.indexOf(container) + 1) + "]"
                : tag;
    }

    /** The values of the attributes named {@code localName}, in any namespace. */
    private static List<String> values(Element element, String localName) {
        List<String> values = new ArrayList<>();
        NamedNodeMap attributes = element.getAttributes();
        for (int index = 0; index < attributes.getLength(); index++) {
            Attr attribute = (Attr) attributes.item(index);
            // xmlns:src declares a namespace and is no attribute.
            if (!XMLConstants.XMLNS_ATTRIBUTE_NS_URI.equals(attribute.getNamespaceURI())
                    && localName.equals(attribute.getLocalName())) {
                values.add(attribute.getValue());
            }
        }
        return values;
    }

    private static List<Element> elements(Document document, String tag) {
        List<Element> found = new ArrayList<>();
        NodeList nodes = document.getElementsByTagName(tag);
        for (int index = 0; index < nodes.getLength(); index++) {
            found.add((Element) nodes.item(index));
        }
        return found;
    }

    /** Two elements can break one rule in the same place. */
    private static void add(List<String> problems, String message) {
        if (!problems.contains(message)) {
            problems.add(message);
        }
    }
}
