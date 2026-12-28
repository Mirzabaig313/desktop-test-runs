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
 * Reads the XML files of the build. They can come from a library, so a DOCTYPE and entities are
 * refused.
 */
final class SafeXml {
    /** Far more than the merged manifest of a large app. */
    static final long MAX_BYTES = 4L * 1024 * 1024;

    /** The namespace of the {@code android:} attributes. */
    static final String ANDROID_NAMESPACE = "http://schemas.android.com/apk/res/android";

    /**
     * The tags that request a permission. {@code <permission>} only declares one for other apps.
     */
    private static final List<String> REQUEST_TAGS =
            List.of("uses-permission", "uses-permission-sdk-23", "uses-permission-sdk-m");

    /** The default handler prints every problem to standard error, with parts of the document. */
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
     * The permissions that a merged manifest requests. A tag counts in any XML namespace, although
     * the rules refuse such elements.
     *
     * @throws GradleException when the file cannot be parsed or a request has no name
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
     * The message about elements with an XML namespace, or null. No rule would see them, since the
     * rules look for plain tag names.
     *
     * @param file the file
     * @param document its parsed form
     * @param hint the end of the message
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

    static Document parse(File file) {
        return parse(file, "AndroidManifest.xml");
    }

    /**
     * Parses an XML file, with namespaces.
     *
     * @param file the file
     * @param key the key that a failure names
     * @throws GradleException when the file is too large or cannot be parsed
     */
    static Document parse(File file, String key) {
        refuseLarge(file, key);
        try {
            DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
            factory.setNamespaceAware(true);
            factory.setFeature(XMLConstants.FEATURE_SECURE_PROCESSING, true);
            factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
            // Never fetches an external DTD or schema.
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
            // The parser's message can quote the document, so only {@code --stacktrace} shows it.
            throw new GradleException(
                    FailureMessage.of(
                            file, key, "cannot be parsed (a DOCTYPE or malformed XML is refused)"),
                    e);
        }
    }
}
