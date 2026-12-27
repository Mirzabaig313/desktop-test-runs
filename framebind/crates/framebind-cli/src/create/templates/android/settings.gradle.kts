// This app's own Gradle project, built with its wrapper (./gradlew), or with `framebind build`.
pluginManagement {
    // The Framebind plugin dev.framebind.app, which builds the app's Rust library and checks its
    // manifest, and which brings the Android Gradle plugin to every module of this project.
    // Gradle takes a plugin from the first repository that has it, and stops at one that does not
    // answer. Google's is asked for Google's groups only; the Plugin Portal comes last, for
    // plugins that are on no other.
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android(\\..*)?")
                includeGroupByRegex("com\\.google(\\..*)?")
                includeGroupByRegex("androidx(\\..*)?")
            }
        }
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

rootProject.name = "{{crate}}"
include(":app")
// framebind add: plugins begin
// framebind add: plugins end
