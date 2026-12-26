// This app's own Gradle project, built with its wrapper (./gradlew), or with `framebind build`.
pluginManagement {
    // The Framebind plugin dev.framebind.app, which builds the app's Rust library and checks its
    // manifest, and which brings the Android Gradle plugin to every module of this project.
    repositories {
        gradlePluginPortal()
        google()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "{{crate}}"
include(":app")
// framebind add: plugins begin
// framebind add: plugins end
