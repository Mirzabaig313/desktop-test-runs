plugins {
    id("com.android.application")
    id("dev.flutter.flutter-gradle-plugin")
}

val allowScreenshots = providers.gradleProperty("framebind.allowScreenshots").orNull == "true"

android {
    namespace = "dev.framebind.fluttertwin"
    compileSdk = flutter.compileSdkVersion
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
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        buildConfigField("boolean", "ALLOW_SCREENSHOTS", allowScreenshots.toString())
    }

    buildTypes {
        release {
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
