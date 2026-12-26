package dev.framebind.host

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

/**
 * What `:host` publishes to Maven Central: the release POM, and the files the publication writes
 * to the unit tests' file repository before they run, against the coordinates, the POM fields and
 * the files Central asks for, the plugin authors' test fixtures among them. The checks are the
 * shared [ReleasePublication]; the version is the Rust workspace's, read from
 * `framebind/Cargo.toml` by its fixed path from the module's folder (`android/host`).
 */
class ReleasePublicationTest {
    private val publication = ReleasePublication(
        artifactId = "host",
        pomName = "Framebind host",
        descriptionStart = "The Android host of Framebind",
        workspaceManifest = "../../Cargo.toml",
        publishesTestFixtures = true,
    )

    @Test
    fun thePomHasTheHostsCoordinates() = publication.checkCoordinates()

    @Test
    fun thePomHasCentralsRequiredFields() = publication.checkCentralFields()

    @Test
    fun thePublishedFolderHoldsEveryFileCentralNeeds() = publication.checkPublishedFolder()
}
