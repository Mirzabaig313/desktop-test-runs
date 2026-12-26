// The one-time Jetpack Compose comparison app: a standalone project, as the native twin, so the
// framework's build never builds it. Built with the framework's wrapper:
// `android/gradlew -p ../benchmarks/android-compose` (from `android/`).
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

rootProject.name = "framebind-compose-twin"
include(":app")
