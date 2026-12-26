import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The native twin of the gallery: Kotlin and the platform's own views, no library in the APK.
// Same SDK levels, JVM target and release setup as the gallery's :app, so release is compared
// with release (spec 2026-11-16-native-twin-benchmarks §2).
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
        // FLAG_SECURE as the gallery's builds, unless a local test build opts in with
        // `-Pframebind.allowScreenshots=true` (the property the gallery reads).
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
            // Debug-signed so it installs locally for measuring, as the gallery's release.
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

// ThemeTest and FieldsSourceTest read these gallery and framework sources at test time
// (RepoSource). Declared as inputs so an edit to one of them alone reruns the unit tests;
// otherwise Gradle sees no change and reports the test task up to date.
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
    // JVM unit tests of the twin's plain-Kotlin logic; never in the APK. The version :host uses.
    testImplementation("junit:junit:4.13.2")
}
