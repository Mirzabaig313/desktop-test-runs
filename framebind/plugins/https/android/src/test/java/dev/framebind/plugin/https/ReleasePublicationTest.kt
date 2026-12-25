package dev.framebind.plugin.https

import dev.framebind.host.plugin.ReleasePublication
import org.junit.Test

/**
 * What `:plugin-https` publishes to Maven Central: the release POM, and the files the publication
 * writes to the unit tests' file repository before they run, against the coordinates, the POM
 * fields, the one dependency and the files Central asks for. The checks are `:host`'s shared
 * [ReleasePublication]; the version is read from `framebind/Cargo.toml` by its fixed path from
 * the module's folder (`plugins/https/android`), not passed in by the build.
 */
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
