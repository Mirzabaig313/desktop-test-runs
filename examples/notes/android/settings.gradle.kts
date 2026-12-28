// A Gradle project of its own, built with the framework's wrapper. It takes the host, the build
// plugin and the secure store from the framework's folders. In an app made by `framebind create`
// they come from Maven Central and the Gradle Plugin Portal.
pluginManagement {
    includeBuild("../../../android/build-logic")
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

rootProject.name = "notes"
include(":app")
include(":host")
project(":host").projectDir = file("../../../android/host")
include(":plugin-secure-store")
project(":plugin-secure-store").projectDir = file("../../../plugins/secure-store/android")
