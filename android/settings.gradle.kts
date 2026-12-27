pluginManagement {
    // The framework's build logic: the plugin dev.framebind.app, which builds the gallery's
    // module and brings AGP to every module of this root.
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
// The lab probe for GPU energy on a Pixel through Firebase Test Lab (lab tooling, never shipped).
include(":lab-energy")
// The demo plugin's native half lives beside its Rust half, in plugins/demo.
include(":plugin-demo")
project(":plugin-demo").projectDir = file("../plugins/demo/android")
// The Live Updates plugin's Kotlin half lives beside its Rust half, in plugins/live-update.
include(":plugin-live-update")
project(":plugin-live-update").projectDir = file("../plugins/live-update/android")
// The HTTPS plugin's Kotlin half lives beside its Rust half, in plugins/https.
include(":plugin-https")
project(":plugin-https").projectDir = file("../plugins/https/android")
// The connectivity plugin's Kotlin half lives beside its Rust half, in plugins/connectivity.
include(":plugin-connectivity")
project(":plugin-connectivity").projectDir = file("../plugins/connectivity/android")
// The file picker plugin's Kotlin half lives beside its Rust half, in plugins/file-picker.
include(":plugin-file-picker")
project(":plugin-file-picker").projectDir = file("../plugins/file-picker/android")
// The secure store plugin's Kotlin half lives beside its Rust half, in plugins/secure-store.
include(":plugin-secure-store")
project(":plugin-secure-store").projectDir = file("../plugins/secure-store/android")
// The notifications plugin's Kotlin half lives beside its Rust half, in plugins/notifications.
include(":plugin-notifications")
project(":plugin-notifications").projectDir = file("../plugins/notifications/android")
