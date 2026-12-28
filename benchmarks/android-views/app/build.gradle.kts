import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
}

val allowScreenshots = providers.gradleProperty("framebind.allowScreenshots").orNull == "true"

android {
    namespace = "dev.framebind.nativetwin"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.framebind.nativetwin"
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        buildConfigField("boolean", "ALLOW_SCREENSHOTS", allowScreenshots.toString())
        if (allowScreenshots) {
            versionNameSuffix = "-screenshots"
        }
    }

    buildFeatures {
        buildConfig = true
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("debug")
            isMinifyEnabled = true
            isShrinkResources = true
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

tasks.withType<Test>().configureEach {
    inputs.files(
        rootProject.file("../../crates/framebind-widgets/src/theme.rs"),
        rootProject.file("../../crates/framebind-widgets/src/button.rs"),
        rootProject.file("../../crates/framebind-widgets/src/field/eye.rs"),
        rootProject.file("../../crates/framebind-gallery/src/fields.rs"),
        rootProject.file("../../crates/framebind-android/src/ime/mod.rs"),
    ).withPropertyName("framebindSources").withPathSensitivity(PathSensitivity.RELATIVE)
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
