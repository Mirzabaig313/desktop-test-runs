// The native twin of the gallery: a standalone project, so the framework's build never builds
// it. Built with the framework's wrapper: `android/gradlew -p ../benchmarks/android-views` (from
// `android/`), so the wrapper jar and its checksum stay in one place.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "framebind-native-twin"
include(":app")
