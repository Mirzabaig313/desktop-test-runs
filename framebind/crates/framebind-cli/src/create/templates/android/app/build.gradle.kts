import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("dev.framebind.app")
}

// The app's manifest sits beside the Gradle project, not in this module's folder. The application
// id comes from it too (app.android.id): do not set one here.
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

    buildTypes {
        // The manifest's android:memtagMode; see the comment there.
        debug {
            manifestPlaceholders["framebindMemtag"] = "sync"
        }
        release {
            manifestPlaceholders["framebindMemtag"] = "async"
            // Debug-signed so a release build installs on your own phone. A store build needs
            // your own signing key.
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
    // HostActivity and the JNI bridge; the Rust side is `crates/{{crate}}-android`.
    implementation("dev.framebind:host:{{version}}")
    // The version the host tests with; the unit tests the plugin generates need it.
    testImplementation("junit:junit:4.13.2")
    // framebind add: plugins begin
    // framebind add: plugins end
}
