import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// Lab tool, never shipped: GPU energy probes for Firebase Test Lab. An empty app whose test APK
// holds one plain Instrumentation, so it adds no dependency. It reaches the gallery, installed
// beside it.
plugins {
    id("com.android.application")
}

android {
    namespace = "dev.framebind.lab.energy"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.framebind.lab.energy"
        // `executeShellCommandRw` needs API 31.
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
