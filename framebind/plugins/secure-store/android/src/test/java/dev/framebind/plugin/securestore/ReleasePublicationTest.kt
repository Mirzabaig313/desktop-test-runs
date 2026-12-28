package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

class ReleasePublicationTest {
    private val publication = ReleasePublication(
        artifactId = "plugin-secure-store",
        pomName = "Framebind secure store plugin",
        descriptionStart = "The secure store plugin of Framebind",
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
