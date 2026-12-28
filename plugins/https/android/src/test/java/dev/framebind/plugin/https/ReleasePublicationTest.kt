package dev.framebind.plugin.https

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

class ReleasePublicationTest {
    private val publication = ReleasePublication(
        artifactId = "plugin-https",
        pomName = "Framebind HTTPS plugin",
        descriptionStart = "The HTTPS plugin of Framebind",
        workspaceManifest = "../../../Cargo.toml",
    )

    @Test
    fun thePomHasThePluginsCoordinates() = publication.checkCoordinates()

    @Test
    fun thePomHasCentralsRequiredFields() = publication.checkCentralFields()

    @Test
    fun thePomDependsOnTheHostAtThisVersion() = publication.checkDependsOnHostOnly()

    @Test
    fun theModuleFileNamesNoTestFixtures() = publication.checkModuleFileNamesNoTestFixtures()

    @Test
    fun thePublishedFolderHoldsEveryFileCentralNeeds() = publication.checkPublishedFolder()
}
