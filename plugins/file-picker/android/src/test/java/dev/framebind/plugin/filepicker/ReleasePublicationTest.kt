package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

class ReleasePublicationTest {
    private val publication = ReleasePublication(
        artifactId = "plugin-file-picker",
        pomName = "Framebind file picker plugin",
        descriptionStart = "The file picker plugin of Framebind",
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
