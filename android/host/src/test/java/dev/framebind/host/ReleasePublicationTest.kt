package dev.framebind.host

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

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
