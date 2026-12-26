import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The one-time Jetpack Compose comparison app (benchmarks/android-compose/README.md): the
// gallery's Home and List pages in Compose with Material 3. Same SDK levels, JVM target and
// release setup as the native twin (benchmarks/android-views/app/build.gradle.kts), so release is
// compared with release.
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val allowScreenshots = providers.gradleProperty("framebind.allowScreenshots").orNull == "true"

// The throwaway certificate of the HTTPS plugin's measure server, given only to a measure build
// (`-Pframebind.labHttpsCa=<pem>`, the property the gallery's build reads). Without it the build
// carries no anchor and its HTTPS page has no host.
val labHttpsCa: String? = providers.gradleProperty("framebind.labHttpsCa").orNull

// The measure server's host: a TLS server on the Mac reached through `adb reverse`; the gallery's
// `MEASURE_HOST`, which `HttpsModelTest` checks.
val labHttpsHost = "localhost:8443"

/**
 * Writes the measure build's network resources: the certificate as `raw/lab_https_ca.pem` and
 * the checked-in template `android/gallery/lab-https/network_security_config_lab.xml` as
 * `xml/network_security_config_lab.xml`: the normal config's rules plus a `domain-config` that
 * trusts that certificate, and nothing else, for `localhost` alone. The Compose twin's build file
 * holds the same class (its own Gradle root reaches no shared build logic), and the twin's
 * `HttpsModelTest` checks the two are equal.
 */
abstract class LabHttpsCaResources : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val certificate: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val template: RegularFileProperty

    @get:OutputDirectory
    abstract val outputDirectory: DirectoryProperty

    @TaskAction
    fun write() {
        val out = outputDirectory.get().asFile
        out.deleteRecursively()
        val raw = out.resolve("raw").apply { mkdirs() }
        val xml = out.resolve("xml").apply { mkdirs() }
        certificate.get().asFile.copyTo(raw.resolve("lab_https_ca.pem"))
        template.get().asFile.copyTo(xml.resolve("network_security_config_lab.xml"))
    }
}

android {
    namespace = "dev.framebind.composetwin"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.framebind.composetwin"
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        // FLAG_SECURE as the gallery's and the twin's builds, unless a local test build opts in
        // with `-Pframebind.allowScreenshots=true` (the property the gallery reads).
        buildConfigField("boolean", "ALLOW_SCREENSHOTS", allowScreenshots.toString())
        if (allowScreenshots) {
            versionNameSuffix = "-screenshots"
        }
        // A measure build never looks like a normal one.
        if (labHttpsCa != null) versionNameSuffix = (versionNameSuffix ?: "") + "-lab-https"
        // The host the HTTPS page asks: the measure server's in a measure build, none in any
        // other (HttpsScreen).
        val allowedHost = if (labHttpsCa != null) labHttpsHost else ""
        buildConfigField("String", "LAB_HTTPS_HOST", "\"$allowedHost\"")
        manifestPlaceholders["framebindNetworkConfig"] =
            if (labHttpsCa != null) {
                "@xml/network_security_config_lab"
            } else {
                "@xml/network_security_config"
            }
        // One phone ABI: Compose's graphics-path library ships a native library per ABI.
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    // The Images page's photos: the gallery's own folder, so both apps draw the same files.
    sourceSets.getByName("main").assets.srcDir(rootProject.file("../../android/gallery/src/main/assets"))

    buildFeatures {
        buildConfig = true
        compose = true
    }

    buildTypes {
        release {
            // Debug-signed so it installs locally for measuring, as the twin's release.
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

if (labHttpsCa != null) {
    val labResources = tasks.register<LabHttpsCaResources>("labHttpsCaResources") {
        certificate.set(file(labHttpsCa))
        // The gallery's template: one copy of the lab trust rules for both apps.
        template.set(
            rootProject.file("../../android/gallery/lab-https/network_security_config_lab.xml"),
        )
        outputDirectory.set(layout.buildDirectory.dir("generated/labHttpsCa/res"))
    }
    androidComponents.onVariants { variant ->
        variant.sources.res?.addGeneratedSourceDirectory(
            labResources,
            LabHttpsCaResources::outputDirectory,
        )
    }
}

// The unit tests read the framework's widget sources (ThemeTest, the control tokens, the icons)
// and the gallery's sources (the Controls cards, the page table, the Home texts, the list fixtures
// and their shared vectors) and the Glass look's (the glass page) at test time; the folders are
// inputs, so an edit to one alone reruns the unit tests.
tasks.withType<Test>().configureEach {
    inputs.dir(rootProject.file("../../crates/framebind-widgets/src"))
        .withPropertyName("framebindWidgetSources").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir(rootProject.file("../../crates/framebind-look-glass/src"))
        .withPropertyName("framebindLookGlassSources").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir(rootProject.file("../../crates/framebind-gallery/src"))
        .withPropertyName("framebindGallerySources").withPathSensitivity(PathSensitivity.RELATIVE)
}

dependencies {
    // Approved for this one-time app only. The BOM pins ui, foundation and material3. 2026.06.01
    // (Compose 1.11.4) is the newest BOM whose libraries compile against SDK 36, the twin's
    // compileSdk: Compose 1.12 asks for 37.
    implementation(platform("androidx.compose:compose-bom:2026.06.01"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    // JVM unit tests of the plain-Kotlin logic; never in the APK. The version the twin uses.
    testImplementation("junit:junit:4.13.2")
}
