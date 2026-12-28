pluginManagement {
    // The plugin dev.framebind.app, which brings the Android plugin to every module.
    includeBuild("build-logic")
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

rootProject.name = "framebind"
include(":gallery")
include(":host")
// Measures GPU energy on a phone. Not part of any app.
include(":lab-energy")
// Each plugin's Kotlin half lies beside its Rust half in plugins/.
include(":plugin-demo")
project(":plugin-demo").projectDir = file("../plugins/demo/android")
include(":plugin-live-update")
project(":plugin-live-update").projectDir = file("../plugins/live-update/android")
include(":plugin-https")
project(":plugin-https").projectDir = file("../plugins/https/android")
include(":plugin-connectivity")
project(":plugin-connectivity").projectDir = file("../plugins/connectivity/android")
include(":plugin-file-picker")
project(":plugin-file-picker").projectDir = file("../plugins/file-picker/android")
include(":plugin-secure-store")
project(":plugin-secure-store").projectDir = file("../plugins/secure-store/android")
include(":plugin-notifications")
project(":plugin-notifications").projectDir = file("../plugins/notifications/android")
