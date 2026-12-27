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
 * The rules the file of {@code android:dataExtractionRules} meets: nothing of the app leaves the
 * phone in a cloud backup or a transfer to another device. {@code android:allowBackup="false"}
 * alone does not stop a transfer from Android 12 on, and Android takes a missing section as
 * "everything".
 *
 * <ul>
 *   <li>{@code cloud-backup} and {@code device-transfer} are both there, and each excludes the
 *       whole of every {@link #DOMAINS domain} with {@code <exclude domain="..." path="." />};
 *   <li>no {@code include} is anywhere in the file, since an included path below an excluded folder
 *       is copied;
 *   <li>the root element is {@code data-extraction-rules}, and no element has an XML namespace.
 * </ul>
 *
 * <p>Each failure names the file and the section, never a path of the app's data.
 */
final class DataExtractionRules {
    /** The file's root element, also the key of a failure about the file as a whole. */
    static final String ROOT = "data-extraction-rules";

    /** The two ways data leaves the phone; both are open where their section is missing. */
    private static final List<String> SECTIONS = List.of("cloud-backup", "device-transfer");

    /**
     * Every place of an app's data that Android copies. {@code root} does not cover the others:
     * each is walked on its own.
     */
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
     * The rules the variant's data extraction rules break.
     *
     * @param mergedManifest the variant's final merged {@code AndroidManifest.xml}
     * @param appFolders the app module's resource folders, highest priority first
     * @param libraryFolders the resource folders of the variant's libraries
     * @return one message per broken rule; empty when no file is named, which
     *     {@link MergedManifestRules} refuses, or it meets every rule
     * @throws org.gradle.api.GradleException naming a file that is too large or cannot be parsed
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

    /**
     * The rules one file breaks.
     *
     * @param rules the file
     * @return one message per broken rule; empty when it meets every rule
     * @throws org.gradle.api.GradleException naming the file when it is too large or cannot be
     *     parsed
     */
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

    /** Every element {@code section} excludes every domain, and there is one. */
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

    /** The domains {@code section} excludes as a whole. */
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
