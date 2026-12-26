import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// Lab tooling, never shipped: the probes that check what a Firebase Test Lab Pixel lets a test do
// (the power-stats dump, a Perfetto trace of the power rails, the lab property, starting, flinging
// and ending the gallery) before a GPU energy A/B is built. The module is a small app (the `--app`
// APK of a Test Lab run: one empty activity, one normal permission, the gallery in `<queries>`)
// whose androidTest APK holds one Instrumentation that targets this module's own package, so it
// can reach the gallery, which is installed beside it. The runner is written against the
// platform's Instrumentation class only: no androidx.test, no JUnit, so the module adds no
// dependency.
plugins {
    id("com.android.application")
}

android {
    namespace = "dev.framebind.lab.energy"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.framebind.lab.energy"
        // UiAutomation.executeShellCommandRw, which takes a script on the shell's stdin, is API 31.
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "dev.framebind.lab.energy.EnergyProbeInstrumentation"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}
