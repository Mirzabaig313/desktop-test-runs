// Passes a plugin's `wire-vectors.txt`, which lies beside its `android/` folder, to the module's
// tests. `WireVectors` in `:host`'s test fixtures reads it. Apply it after the plugins block.
//
// It uses Gradle's own API only, since a script applied by path cannot see the Android plugin's
// types.

tasks.withType<Test>().configureEach {
    val vectors = "../wire-vectors.txt"
    inputs.file(layout.projectDirectory.file(vectors))
        .withPropertyName("wireVectors")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("framebind.wireVectors", vectors)
}
