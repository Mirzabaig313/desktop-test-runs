// The framework's build logic: the Gradle plugin `dev.framebind.app`, which every app's Gradle
// root loads with `pluginManagement { includeBuild("<path>/framebind/android/build-logic") }`.
dependencyResolutionManagement {
    repositories {
        // AGP comes from Google's repository, its own dependencies from Maven Central.
        google()
        mavenCentral()
    }
}

rootProject.name = "framebind-build-logic"
