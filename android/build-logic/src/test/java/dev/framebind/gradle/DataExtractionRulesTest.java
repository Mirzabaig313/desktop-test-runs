package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * {@link DataExtractionRules} on files in a temporary folder, and once in a build. The search for
 * the file among the variant's resources is that of {@link NetworkConfigRulesTest}.
 */
public class DataExtractionRulesTest {
    /** The files; JUnit deletes them after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String INCLUDE_REFUSED =
            "copies a part of the app's data off the device; remove it";

    private static String good() throws IOException {
        return Files.readString(GradleFixture.GALLERY_EXTRACTION_RULES.toPath());
    }

    private File write(String path, String text) throws IOException {
        File file = new File(folder.getRoot(), path);
        Files.createDirectories(file.getParentFile().toPath());
        Files.writeString(file.toPath(), text);
        return file;
    }

    private static String open(String domains) {
        return "lets data off the device: add <exclude domain=\"...\" path=\".\" /> for " + domains;
    }

    @Test
    public void theGallerysFilePasses() throws IOException {
        assertEquals(List.of(), DataExtractionRules.problems(write("r.xml", good())));
    }

    @Test
    public void anEmptyFileOrSectionIsRefused() throws IOException {
        String missing =
                "is missing, which Android takes as everything; exclude every domain in it";
        File empty = write("e.xml", "<data-extraction-rules/>");
        assertEquals(
                List.of(
                        FailureMessage.of(empty, "cloud-backup", missing),
                        FailureMessage.of(empty, "device-transfer", missing)),
                DataExtractionRules.problems(empty));
        File sections =
                write("s.xml",
                        "<data-extraction-rules><cloud-backup/><device-transfer/>"
                                + "</data-extraction-rules>");
        String all = open(String.join(", ", DataExtractionRules.DOMAINS));
        assertEquals(
                List.of(
                        FailureMessage.of(sections, "cloud-backup", all),
                        FailureMessage.of(sections, "device-transfer", all)),
                DataExtractionRules.problems(sections));
    }

    /** One domain left out, and one of which only a part is excluded. */
    @Test
    public void aDomainThatIsOpenIsNamed() throws IOException {
        String line = "<exclude domain=\"database\" path=\".\" />";
        String text = good();
        assertTrue(text, text.contains(line));
        for (String instead : List.of("", "<exclude domain=\"database\" path=\"a.db\" />")) {
            File file = write("d.xml", text.replace(line, instead));
            assertEquals(
                    instead,
                    List.of(
                            FailureMessage.of(file, "cloud-backup", open("database")),
                            FailureMessage.of(file, "device-transfer", open("database"))),
                    DataExtractionRules.problems(file));
        }
    }

    @Test
    public void anIncludeIsRefused() throws IOException {
        String section = "</device-transfer>";
        File file =
                write("i.xml",
                        good().replace(
                                section, "<include domain=\"file\" path=\"a\" />" + section));
        assertEquals(
                List.of(FailureMessage.of(file, "include", INCLUDE_REFUSED)),
                DataExtractionRules.problems(file));
    }

    @Test
    public void anotherRootIsRefused() throws IOException {
        File file = write("o.xml", "<full-backup-content/>");
        assertEquals(
                List.of(
                        FailureMessage.of(file, "data-extraction-rules",
                                "is not the root element, so the file holds no data extraction"
                                        + " rules")),
                DataExtractionRules.problems(file));
    }

    @Test
    public void theFileOfTheMergedManifestIsRead() throws IOException {
        File app = write("app/xml/r.xml", "<data-extraction-rules/>");
        File manifest =
                write("AndroidManifest.xml",
                        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">"
                                + "<application android:dataExtractionRules=\"@xml/r\"/>"
                                + "</manifest>");
        List<File> folders = List.of(app.getParentFile().getParentFile());
        assertEquals(
                DataExtractionRules.problems(app),
                DataExtractionRules.variantProblems(manifest, folders, List.of()));
        assertEquals(
                List.of(
                        FailureMessage.of(manifest, "application.android:dataExtractionRules",
                                "names an XML resource that no xml folder of the app's or its"
                                        + " libraries' resources holds")),
                DataExtractionRules.variantProblems(manifest, List.of(), List.of()));
    }

    @Test
    public void aBuildWithEmptyRulesStops() throws IOException {
        GradleFixture fixture = new GradleFixture(folder.getRoot());
        fixture.write(
                "app/src/main/res/xml/data_extraction_rules.xml", "<data-extraction-rules />\n");
        BuildResult result = fixture.runner(":app:processReleaseManifest").buildAndFail();
        assertEquals(
                TaskOutcome.FAILED, result.task(":app:checkNetworkConfigRelease").getOutcome());
        assertTrue(result.getOutput(), result.getOutput().contains("device-transfer"));
    }
}
