// A plugin's shared wire vectors, `wire-vectors.txt` beside the plugin's `android/` folder, which
// the plugin's Rust half's tests read too. A plugin module applies this file after its plugins
// block with `apply(from = "../../../android/gradle/wire-vectors.gradle.kts")`, a path relative to
// the module, so it holds in any Gradle root that includes the module.
//
// Every test task of the module gets the file's path in the system property
// `framebind.wireVectors`, relative to the module's folder, which is the working folder of its
// JVM tests; the tests read the file from there with `WireVectors.text()`, in `:host`'s test
// fixtures (`dev.framebind.host.plugin.WireVectors`, whose `PROPERTY` names the same key). The
// file is an input of every test task, so an edit of it runs the tests again instead of leaving
// them up to date.
//
// The script uses Gradle's own API only: a script applied by path cannot see the Android Gradle
// plugin's types (D-PLUGIN-17), so it adds no generated test resource.

tasks.withType<Test>().configureEach {
    val vectors = "../wire-vectors.txt"
    inputs.file(layout.projectDirectory.file(vectors))
        .withPropertyName("wireVectors")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("framebind.wireVectors", vectors)
}
