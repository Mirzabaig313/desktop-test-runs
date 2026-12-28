package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;

/**
 * The rules for the file that {@code android:dataExtractionRules} names: no data of the app leaves
 * the phone in a cloud backup or in a transfer to another device. {@code
 * android:allowBackup="false"} does not stop a transfer from Android 12 on.
 *
 * <p>{@code cloud-backup} and {@code device-transfer} must both be there, since Android takes a
 * missing one as "everything", and each must exclude every {@link #DOMAINS domain} as a whole.
 * {@code include} is refused.
 */
final class DataExtractionRules {
    /** The root element, and the key of a failure about the whole file. */
    static final String ROOT = "data-extraction-rules";

    private static final List<String> SECTIONS = List.of("cloud-backup", "device-transfer");

    /** Every place that Android copies from. {@code root} does not include the others. */
    static final List<String> DOMAINS =
            List.of(
                    "root",
                    "file",
                    "database",
                    "sharedpref",
                    "external",
                    "device_root",
                    "device_file",
                    "device_database",
                    "device_sharedpref");

    private DataExtractionRules() {}

    /**
     * One message for each rule that the variant's file breaks. Empty when the manifest names none,
     * which {@link MergedManifestRules} refuses.
     *
     * @param mergedManifest the variant's final merged {@code AndroidManifest.xml}
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @throws org.gradle.api.GradleException for a file that is too large or cannot be parsed
     */
    static List<String> variantProblems(
            File mergedManifest, List<File> appFolders, Collection<File> libraryFolders) {
        List<String> problems = new ArrayList<>();
        List<File> files =
                NetworkConfigRules.shippedFiles(
                        mergedManifest,
                        SafeXml.parse(mergedManifest),
                        "dataExtractionRules",
                        "data extraction rules",
                        appFolders,
                        libraryFolders,
                        problems);
        for (File file : files) {
            problems.addAll(problems(file));
        }
        return problems;
    }

    /** One message for each rule that the file breaks. */
    static List<String> problems(File rules) {
        Document document = SafeXml.parse(rules, ROOT);
        List<String> problems = new ArrayList<>();
        String namespaced = SafeXml.namespacedElementsProblem(rules, document, "");
        if (namespaced != null) {
            problems.add(namespaced);
        }
        if (!ROOT.equals(document.getDocumentElement().getTagName())) {
            problems.add(
                    FailureMessage.of(
                            rules,
                            ROOT,
                            "is not the root element, so the file holds no data extraction rules"));
            return problems;
        }
        if (document.getElementsByTagName("include").getLength() > 0) {
            problems.add(
                    FailureMessage.of(
                            rules,
                            "include",
                            "copies a part of the app's data off the device; remove it"));
        }
        for (String section : SECTIONS) {
            checkSection(rules, document, section, problems);
        }
        return problems;
    }

    private static void checkSection(
            File rules, Document document, String section, List<String> problems) {
        NodeList found = document.getElementsByTagName(section);
        if (found.getLength() == 0) {
            problems.add(
                    FailureMessage.of(
                            rules,
                            section,
                            "is missing, which Android takes as everything; exclude every domain"
                                    + " in it"));
        }
        for (int index = 0; index < found.getLength(); index++) {
            Set<String> excluded = excludedDomains((Element) found.item(index));
            List<String> open =
                    DOMAINS.stream().filter(domain -> !excluded.contains(domain)).toList();
            if (!open.isEmpty()) {
                problems.add(
                        FailureMessage.of(
                                rules,
                                section,
                                "lets data off the device: add <exclude domain=\"...\""
                                        + " path=\".\" /> for "
                                        + String.join(", ", open)));
            }
        }
    }

    private static Set<String> excludedDomains(Element section) {
        Set<String> domains = new HashSet<>();
        NodeList excludes = section.getElementsByTagName("exclude");
        for (int index = 0; index < excludes.getLength(); index++) {
            Element exclude = (Element) excludes.item(index);
            if (".".equals(exclude.getAttribute("path"))) {
                domains.add(exclude.getAttribute("domain"));
            }
        }
        return domains;
    }
}
