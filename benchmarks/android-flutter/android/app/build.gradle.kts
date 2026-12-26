plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Screenshots stay blocked (FLAG_SECURE) unless a local test build passes
// `--android-project-arg framebind.allowScreenshots=true`, as the Compose twin.
val allowScreenshots = providers.gradleProperty("framebind.allowScreenshots").orNull == "true"

android {
    namespace = "dev.framebind.fluttertwin"
    compileSdk = flutter.compileSdkVersion
    // Flutter 3.50.1 asks for NDK 28.2.13676358, which is not installed; the NDK installed for
    // the framework is used instead (AGP only strips the prebuilt libraries with it).
    ndkVersion = "30.0.16248370"

    buildFeatures {
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "dev.framebind.fluttertwin"
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        buildConfigField("boolean", "ALLOW_SCREENSHOTS", allowScreenshots.toString())
    }

    buildTypes {
        release {
            // Debug-signed, as the other comparison apps: never published, no key created.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
