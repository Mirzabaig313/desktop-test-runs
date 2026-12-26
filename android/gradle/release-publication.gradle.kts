// The release publication every published Android library of the framework shares: `:host`,
// `:plugin-https`, `:plugin-connectivity` and `:plugin-file-picker` apply this file after
// `maven-publish`, beside publishing.gradle.kts, with `apply(from = ...)` and a path relative to
// the module, so it holds in every Gradle root that includes the module. The module registers its
// publication `release` (its artifact id, POM name and description) and its AGP component
// (`singleVariant("release")`); this file gives that publication the component and an empty javadoc
// JAR, adds the file repositories `staging` and `unitTest` in the module's build folder, and passes
// the release POM and the `unitTest` repository to the module's unit tests, which check what the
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

/**
 * Registers a file repository in the build folder that the release publication is published to,
 * emptied before each publish so a file the publication no longer has does not stay behind.
 * Gradle writes each file's checksums there.
 */
fun fileRepository(name: String, folder: String): Provider<Directory> {
    val location = layout.buildDirectory.dir(folder)
    publishing.repositories.maven {
        this.name = name
        url = uri(location)
    }
    val capitalized = name.replaceFirstChar { it.uppercase() }
    val clean = tasks.register<Delete>("clean${capitalized}Repository") { delete(location) }
    tasks.named { it == "publishReleasePublicationTo${capitalized}Repository" }.configureEach {
        dependsOn(clean)
    }
    return location
}

// The release route's repository: what an upload to Maven Central takes, signed with
// -Pframebind.sign=true (the release plan, section 9).
fileRepository("staging", "staging-repo")

// The unit tests' own repository: a test build never passes -Pframebind.sign, so it is
// unsigned, and a test run leaves the staging files alone.
val unitTestRepository = fileRepository("unitTest", "unit-test-repo")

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
