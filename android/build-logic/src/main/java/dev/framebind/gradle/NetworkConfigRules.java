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
 * The rules a variant's network security config meets, and how the check finds the config the
 * variant ships. Android reads the file the merged manifest's
 * {@code android:networkSecurityConfig} names, and ignores {@code android:usesCleartextTraffic}
 * once one is named, so these rules are what keeps clear text and user-installed CAs out:
 *
 * <ul>
 *   <li>{@code cleartextTrafficPermitted} on {@code base-config} and on every
 *       {@code domain-config}, nested ones included, is absent or the literal {@code false};
 *   <li>a {@code certificates} element names {@code system} or a bundled certificate,
 *       {@code @raw/<name>}; {@code user} (the CAs the phone's user or a device policy installs)
 *       is refused everywhere but in {@code debug-overrides}, and there only in a debuggable
 *       variant whose app manifest carries the named line {@link #USER_CA_IN_DEBUG};
 *   <li>the file's root element is {@code network-security-config}, and no element has an XML
 *       namespace, since the rules find elements by their plain tag name;
 *   <li>no {@code values} file of the app or a library aliases the config's name to another
 *       resource, which would ship in place of the file checked;
 *   <li>the merged manifest's target SDK is at least {@link #MIN_TARGET_SDK}, where the platform's
 *       defaults for what a config leaves out are the safe ones.
 * </ul>
 *
 * <p>An attribute is read in any XML namespace ({@code x:src} counts as {@code src}), so a
 * namespace cannot hide a value the platform may read. Each failure names the file and the element,
 * never a value: domain names and certificate names stay out of the build log.
 */
final class NetworkConfigRules {
    /**
     * The named line that lets a debuggable variant's {@code debug-overrides} trust user-installed
     * CAs. It is a manifest-only switch: unlike a {@link SecurityOptOut}, no Rust marker goes with
     * it. It unlocks nothing in a variant that is not debuggable.
     */
    static final String USER_CA_IN_DEBUG = SecurityOptOut.KEY_PREFIX + "user-ca-in-debug";

    /** The config's root element, also the key of a failure about the file as a whole. */
    static final String ROOT = "network-security-config";

    /** What the key of a failure about an attribute of {@code <application>} starts with. */
    private static final String APPLICATION_KEY = "application.android:";

    private static final String CONFIG_NAME = "networkSecurityConfig";

    /** The key of a failure about the merged manifest's reference to the config. */
    static final String CONFIG_ATTRIBUTE = APPLICATION_KEY + CONFIG_NAME;

    /**
     * An XML resource as an app names it: {@code @xml/} and a file-based resource name, which AGP
     * requires to be a lower-case letter followed by lower-case letters, digits or underscores. The
     * name becomes part of a path, so nothing else passes ({@code ..}, a package prefix, a
     * placeholder).
     */
    private static final Pattern XML_REFERENCE = Pattern.compile("@xml/([a-z][a-z0-9_]*)");

    /**
     * The lowest target SDK whose platform defaults the rules rely on: no clear text unless a
     * config allows it (28), and only the system's CAs unless a config adds others (24).
     */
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
     * The rules the variant's network security config breaks.
     *
     * @param mergedManifest the variant's final merged {@code AndroidManifest.xml}
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @param debuggable whether the variant is debuggable
     * @param userCaInDebug whether the app's manifest carries {@link #USER_CA_IN_DEBUG}
     * @return one message per broken rule; empty when no config is named or it meets every rule
     * @throws org.gradle.api.GradleException naming a file that is too large or cannot be parsed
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
     * The files the variant ships for the XML resource that {@code <application>} names in one
     * attribute. A name that is not {@code @xml/<name>}, one no resource folder holds, and an alias
     * of it add a failure.
     *
     * @param mergedManifest the variant's final merged manifest, for the messages
     * @param manifest its parsed form
     * @param attribute the attribute's name, without its {@code android:} prefix
     * @param what what the resource is, for the messages
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @param problems the list the failures are added to
     * @return the files; none when the attribute is absent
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

    /**
     * The resource names the merged manifest's {@code <application>} elements give in
     * {@code attribute}; a value that is not {@code @xml/<name>} adds a failure instead.
     */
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
     * The target SDK is 28 or more: the rules accept an absent {@code cleartextTrafficPermitted}
     * and an absent {@code trust-anchors}, whose platform defaults refuse clear text from target
     * SDK 28 and trust only the system's CAs from 24. A {@code <uses-sdk>} without
     * {@code targetSdkVersion} targets its {@code minSdkVersion}, and one without either targets
     * 1, as the platform reads them. A codename (a preview SDK) is refused with the rest.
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
     * No {@code values} file of {@code resourceFolder} aliases the file: an
     * {@code <item type="xml" name="<name>">} (or {@code <xml name="<name>">}) in a layer above the
     * file, or in a library, replaces that file in the merged resources with whatever it
     * points to, which this check does not read. Every {@code values} and {@code values-*} folder
     * is read, at any priority, so the check fails closed: a file and an alias of one name in one
     * layer is a duplicate AGP refuses anyway. Names and types are read in any XML namespace.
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

    /** The {@code .xml} files of the {@code values} and {@code values-*} folders, sorted. */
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

    /** A folder's entries, sorted; none when it is not a folder. */
    private static List<File> sortedChildren(File folder) {
        File[] children = folder.listFiles();
        if (children == null) {
            return List.of();
        }
        // Sorted: the order listFiles returns differs between file systems.
        Arrays.sort(children);
        return List.of(children);
    }

    /**
     * The files of the resource {@code xml/<name>} the variant ships, as the resource merger
     * chooses them. Each folder name ({@code xml}, {@code xml-v31}, ...) is a resource of its own
     * that the platform may pick at run time, so each is checked: for one the app holds, the file
     * of the first of the app's resource folders that has it; for one the app does not hold, the
     * file of every library that has it, since a library's resource is merged in where the app has
     * none and the check does not decide which library's wins.
     *
     * @param name the resource name
     * @param appFolders the app module's resource folders, highest priority first; a folder that
     *     does not exist is skipped
     * @param libraryFolders the resource folders of the variant's libraries
     * @return the files: the app's by folder name, then the libraries'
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

    /** The files {@code xml/<name>.xml} and {@code xml-<qualifiers>/<name>.xml} of one folder. */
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
     * The rules one network security config file breaks.
     *
     * @param config the file
     * @param debuggable whether the variant is debuggable
     * @param userCaInDebug whether the app's manifest carries {@link #USER_CA_IN_DEBUG}
     * @return one message per broken rule, each once; empty when it meets every rule
     * @throws org.gradle.api.GradleException naming the file when it is too large or cannot be
     *     parsed (a DOCTYPE, and so any external entity, is refused)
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

    /**
     * A {@code certificates} element names {@code system} or {@code @raw/<name>}; {@code user}
     * only in {@code debug-overrides}, in a debuggable variant, with the named line.
     */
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

    /** The nearest ancestor that is a base-config, domain-config or debug-overrides; else null. */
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
     * The element's tag names from its container (or from below the root when it has none) down to
     * it, joined by {@code /}: {@code base-config/trust-anchors/certificates}.
     */
    private static String path(Element element, Element container, List<Element> domainConfigs) {
        StringBuilder path = new StringBuilder(element.getTagName());
        Node node = element.getParentNode();
        // The root element is left out: every path starts below it.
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
     * A container's name in a key: its tag, and for a {@code domain-config} its place among all of
     * them in document order, counted from 1 ({@code domain-config[2]}); a domain name is a value
     * and is never shown.
     */
    private static String containerKey(Element container, List<Element> domainConfigs) {
        String tag = container.getTagName();
        return tag.equals(DOMAIN_CONFIG)
                ? tag + "[" + (domainConfigs.indexOf(container) + 1) + "]"
                : tag;
    }

    /** The values of the attributes of {@code element} named {@code localName}, any namespace. */
    private static List<String> values(Element element, String localName) {
        List<String> values = new ArrayList<>();
        NamedNodeMap attributes = element.getAttributes();
        for (int index = 0; index < attributes.getLength(); index++) {
            Attr attribute = (Attr) attributes.item(index);
            // A namespace declaration such as xmlns:src is not an attribute the platform reads.
            if (!XMLConstants.XMLNS_ATTRIBUTE_NS_URI.equals(attribute.getNamespaceURI())
                    && localName.equals(attribute.getLocalName())) {
                values.add(attribute.getValue());
            }
        }
        return values;
    }

    /** The {@code tag} elements at any depth, in document order. */
    private static List<Element> elements(Document document, String tag) {
        List<Element> found = new ArrayList<>();
        NodeList nodes = document.getElementsByTagName(tag);
        for (int index = 0; index < nodes.getLength(); index++) {
            found.add((Element) nodes.item(index));
        }
        return found;
    }

    /** Adds {@code message} unless it is there: two elements may break one rule in one place. */
    private static void add(List<String> problems, String message) {
        if (!problems.contains(message)) {
            problems.add(message);
        }
    }
}
