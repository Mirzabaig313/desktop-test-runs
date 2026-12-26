package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import java.util.SortedSet;
import java.util.TreeSet;
import javax.xml.XMLConstants;
import javax.xml.parsers.DocumentBuilder;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.parsers.ParserConfigurationException;
import org.gradle.api.GradleException;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;
import org.xml.sax.ErrorHandler;
import org.xml.sax.SAXException;
import org.xml.sax.SAXParseException;

/**
 * Reads a merged Android manifest, or another XML file of the build such as a network security
 * config. Each is parsed as untrusted XML, as the gallery's check did: no DOCTYPE (so no external
 * entity and no DTD is loaded) and no entity expansion.
 */
final class SafeXml {
    /**
     * The largest merged manifest read: 4 MiB. The gallery's is about 4 KB; an app with many
     * libraries stays far below this.
     */
    static final long MAX_BYTES = 4L * 1024 * 1024;

    /** The namespace of every {@code android:} attribute. */
    static final String ANDROID_NAMESPACE = "http://schemas.android.com/apk/res/android";

    /**
     * The three tags that request a permission; {@code uses-permission-sdk-m} is another spelling
     * of {@code uses-permission-sdk-23}. A {@code <permission>} or {@code <permission-tree>}
     * element declares a permission for other apps to request and grants this app nothing, so it
     * is not read.
     */
    private static final List<String> REQUEST_TAGS =
            List.of("uses-permission", "uses-permission-sdk-23", "uses-permission-sdk-m");

    /**
     * Rethrows every parse problem. The default handler prints each one to standard error, a
     * log the plugin never writes and that can quote the document.
     */
    private static final ErrorHandler RETHROW =
            new ErrorHandler() {
                @Override
                public void warning(SAXParseException e) throws SAXException {
                    throw e;
                }

                @Override
                public void error(SAXParseException e) throws SAXException {
                    throw e;
                }

                @Override
                public void fatalError(SAXParseException e) throws SAXException {
                    throw e;
                }
            };

    private SafeXml() {}

    /**
     * The permissions a merged manifest requests, from every request tag. A request tag counts in
     * any XML namespace ({@code <x:uses-permission>} too): the rules refuse a namespaced element
     * ({@link #namespacedElementsProblem}), and until then it is read as the request it may be.
     *
     * @param mergedManifest the variant's merged {@code AndroidManifest.xml}
     * @return the full permission names, sorted
     * @throws GradleException naming the file when it cannot be parsed or a request has no name
     */
    static SortedSet<String> requestedPermissions(File mergedManifest) {
        Document document = parse(mergedManifest);
        SortedSet<String> requested = new TreeSet<>();
        for (String tag : REQUEST_TAGS) {
            NodeList nodes = document.getElementsByTagNameNS("*", tag);
            for (int index = 0; index < nodes.getLength(); index++) {
                Element element = (Element) nodes.item(index);
                if (!element.hasAttributeNS(ANDROID_NAMESPACE, "name")) {
                    throw new GradleException(
                            FailureMessage.of(
                                    mergedManifest, tag, "an element has no android:name"));
                }
                requested.add(element.getAttributeNS(ANDROID_NAMESPACE, "name"));
            }
        }
        return requested;
    }

    /**
     * The failure for the elements of a merged manifest that have an XML namespace. The manifest's
     * own elements have none (attributes in the {@code android:} namespace are another matter), and
     * every rule finds its elements by their plain tag name, so {@code <x:activity>} or
     * {@code <x:uses-permission>} would pass each of them unseen.
     *
     * @param file the merged manifest
     * @param document its parsed form
     * @param hint the text ending the message, such as a pointer to the merge report
     * @return the message, or null when no element has a namespace
     */
    static String namespacedElementsProblem(File file, Document document, String hint) {
        int count = 0;
        NodeList elements = document.getElementsByTagName("*");
        for (int index = 0; index < elements.getLength(); index++) {
            if (elements.item(index).getNamespaceURI() != null) {
                count++;
            }
        }
        if (count == 0) {
            return null;
        }
        return FailureMessage.of(
                file,
                "namespaced-element",
                (count == 1 ? "an element has" : count + " elements have")
                        + " an XML namespace; the rules read only elements with none, so they would"
                        + " not see "
                        + (count == 1 ? "it; remove it" : "them; remove them")
                        + hint);
    }

    /** Fails, naming the file and {@code key}, when it is larger than {@link #MAX_BYTES}. */
    private static void refuseLarge(File file, String key) {
        long size;
        try {
            size = Files.size(file.toPath());
        } catch (IOException e) {
            throw new GradleException(FailureMessage.of(file, key, "cannot be read"), e);
        }
        if (size > MAX_BYTES) {
            throw new GradleException(
                    FailureMessage.of(
                            file, key, "is larger than " + MAX_BYTES + " bytes, the most read"));
        }
    }

    /**
     * Parses a merged manifest with no DOCTYPE and no entity expansion.
     *
     * @param file the merged manifest
     * @return the document, namespace-aware
     * @throws GradleException naming the file when it cannot be parsed
     */
    static Document parse(File file) {
        return parse(file, "AndroidManifest.xml");
    }

    /**
     * Parses an XML file with no DOCTYPE and no entity expansion.
     *
     * @param file the file
     * @param key the key a failure names, such as the file's root element
     * @return the document, namespace-aware
     * @throws GradleException naming the file and {@code key} when it is too large or cannot be
     *     parsed
     */
    static Document parse(File file, String key) {
        refuseLarge(file, key);
        try {
            DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
            factory.setNamespaceAware(true);
            factory.setFeature(XMLConstants.FEATURE_SECURE_PROCESSING, true);
            factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
            // No external DTD or schema is ever fetched; a parser that refuses these fails below.
            factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_DTD, "");
            factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_SCHEMA, "");
            factory.setExpandEntityReferences(false);
            DocumentBuilder builder = factory.newDocumentBuilder();
            builder.setErrorHandler(RETHROW);
            return builder.parse(file);
        } catch (ParserConfigurationException
                | SAXException
                | IOException
                | IllegalArgumentException e) {
            // The parser's own message can quote the document; the cause keeps it for
            // --stacktrace.
            throw new GradleException(
                    FailureMessage.of(
                            file, key, "cannot be parsed (a DOCTYPE or malformed XML is refused)"),
                    e);
        }
    }
}
