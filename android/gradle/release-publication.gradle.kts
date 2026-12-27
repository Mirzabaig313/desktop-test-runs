// The release publication every published Android library of the framework shares: `:host`,
// `:plugin-https`, `:plugin-connectivity`, `:plugin-file-picker`, `:plugin-secure-store` and
// `:plugin-notifications` apply this file after `maven-publish`, beside publishing.gradle.kts, with
// `apply(from = ...)` and a path relative to the module, so it holds in every Gradle root that
// includes the module. The module registers its publication `release` (its artifact id, POM name and
// description) and its AGP component (`singleVariant("release")`); this file gives that publication
// the component and an empty javadoc JAR, and passes the release POM and the file repository
// `unitTest`, which publishing.gradle.kts adds, to the module's unit tests, which check what the
// publication writes.
//
// The script uses Gradle's own API only: a script applied by path cannot see the Android Gradle
// plugin's types (D-PLUGIN-17).

val publishing = the<PublishingExtension>()

/**
 * An empty javadoc JAR: Maven Central asks for one beside every artifact and accepts a
 * placeholder. AGP's own javadoc JAR runs Dokka, a tool this build does not use.
 */
val emptyJavadocJar = tasks.register<Jar>("emptyJavadocJar") {
    archiveClassifier.set("javadoc")
}

val releasePublications = publishing.publications.withType<MavenPublication>()
    .matching { it.name == "release" }

releasePublications.configureEach { artifact(emptyJavadocJar) }

// AGP creates the `release` component once the variants exist, after the module's build file
// runs; the publication takes it when it appears instead of in an afterEvaluate block.
components.matching { it.name == "release" }.configureEach {
    val component = this
    releasePublications.configureEach { from(component) }
}

/** Passes files to the tests as system properties, read when the test task starts. */
abstract class PathArguments : CommandLineArgumentProvider {
    @get:Internal
    abstract val paths: MapProperty<String, FileSystemLocation>

    override fun asArguments(): List<String> =
        paths.get().map { (name, location) -> "-D$name=${location.asFile.path}" }
}

// The module's ReleasePublicationTest reads the release POM and the files the publication writes
// to the unit tests' repository (the release variant is built for it).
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
