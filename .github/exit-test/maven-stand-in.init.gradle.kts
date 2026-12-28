// Gradle settings of the machine, not of the app: the app's own files stay as `framebind create` wrote
// them. A plain Maven folder stands in for Maven Central, for the group dev.framebind and the groups
// below it. Gradle asks no other repository for those, so nothing can come from another place.
//
// The Gradle Plugin Portal is taken out: the plugin dev.framebind.app has to be found through its
// marker in a plain Maven repository.
import org.gradle.api.artifacts.dsl.RepositoryHandler
import org.gradle.api.artifacts.repositories.MavenArtifactRepository

fun RepositoryHandler.takeFramebindFromTheFolder() {
    exclusiveContent {
        forRepository {
            maven {
                name = "framebindStandIn"
                url = uri("@MAVEN@")
            }
        }
        filter { includeGroupAndSubgroups("dev.framebind") }
    }
}

settingsEvaluated {
    val plugins = pluginManagement.repositories
    val portal = plugins.filter {
        it is MavenArtifactRepository && it.url.host == "plugins.gradle.org"
    }
    // The template names the portal. When it no longer does, this file proves less than it says.
    if (portal.isEmpty()) throw GradleException("exit test: the app names no Plugin Portal")
    portal.forEach { plugins.remove(it) }
    plugins.takeFramebindFromTheFolder()
    dependencyResolutionManagement.repositories.takeFramebindFromTheFolder()
    println("exit test: plugins come from " + plugins.joinToString { it.name })
}
