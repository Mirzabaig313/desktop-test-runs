import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("dev.framebind.app")
}

// The application id comes from this file (app.android.id), so do not set one below.
framebindApp {
    manifest.set(file("../../framebind-app.properties"))
}

android {
    namespace = "{{id}}"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
    }

    // The app's pictures, for every platform. The folder may be missing.
    sourceSets.getByName("main").assets.srcDir("../../assets")

    buildTypes {
        // The value of android:memtagMode in AndroidManifest.xml: sync finds the exact place of a
        // memory error, async costs less.
        debug {
            manifestPlaceholders["framebindMemtag"] = "sync"
        }
        release {
            manifestPlaceholders["framebindMemtag"] = "async"
            // Lets a release build run on your own phone. Use your own signing key before you give
            // the app to anyone.
            signingConfig = signingConfigs.getByName("debug")
            isMinifyEnabled = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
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

dependencies {
    // The same version as the Framebind crates in Cargo.toml.
    implementation("dev.framebind:host:{{version}}")
    // For the unit tests the Framebind plugin generates.
    testImplementation("junit:junit:4.13.2")
    // framebind add: plugins begin
    // framebind add: plugins end
}
