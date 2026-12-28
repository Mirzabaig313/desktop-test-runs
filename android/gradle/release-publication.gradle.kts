// The `release` publication of an Android library. Apply it after `maven-publish`, with
// publishing.gradle.kts. The module registers the publication and `singleVariant("release")`. This
// file adds the component and a javadoc JAR, and passes the results to the module's
// ReleasePublicationTest.
//
// It uses Gradle's own API only, since a script applied by path cannot see the Android plugin's
// types.

val publishing = the<PublishingExtension>()

/**
 * Maven Central asks for a javadoc JAR and accepts an empty one. The Android plugin's own needs
 * Dokka.
 */
val emptyJavadocJar = tasks.register<Jar>("emptyJavadocJar") {
    archiveClassifier.set("javadoc")
}

val releasePublications = publishing.publications.withType<MavenPublication>()
    .matching { it.name == "release" }

releasePublications.configureEach { artifact(emptyJavadocJar) }

// The Android plugin creates the `release` component late, after the module's build file has run.
components.matching { it.name == "release" }.configureEach {
    val component = this
    releasePublications.configureEach { from(component) }
}

/** Passes files to the tests as system properties. */
abstract class PathArguments : CommandLineArgumentProvider {
    @get:Internal
    abstract val paths: MapProperty<String, FileSystemLocation>

    override fun asArguments(): List<String> =
        paths.get().map { (name, location) -> "-D$name=${location.asFile.path}" }
}

tasks.withType<Test>().configureEach {
    dependsOn(
        "generatePomFileForReleasePublication",
        "publishReleasePublicationToUnitTestRepository",
    )
    val unitTestRepository = layout.buildDirectory.dir("unit-test-repo")
    val releasePom = layout.buildDirectory.file("publications/release/pom-default.xml")
    inputs.files(releasePom).withPropertyName("releasePom")
        .withPathSensitivity(PathSensitivity.NAME_ONLY)
    inputs.dir(unitTestRepository).withPropertyName("unitTestRepository")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    jvmArgumentProviders.add(
        objects.newInstance<PathArguments>().apply {
            paths.put("framebind.test.releasePom", releasePom)
            paths.put("framebind.test.unitTestRepository", unitTestRepository)
        },
    )
}
