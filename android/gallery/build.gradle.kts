import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("dev.framebind.app")
}

// The throwaway certificate of the HTTPS plugin's measure server, given only to a measure build
// (`scripts/build-android.sh release --lab-https-ca <pem>`). Without it the build carries no
// anchor and allows the plugin no host.
val labHttpsCa: String? = providers.gradleProperty("framebind.labHttpsCa").orNull

// The measure server's host: a TLS server on the Mac reached through `adb reverse`. It is
// `MEASURE_HOST` of crates/framebind-gallery, and the Compose twin's `HttpsModelTest` checks so.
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
    namespace = "dev.framebind.gallery"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        // The host the HTTPS plugin allows: the measure server's in a measure build, none in any
        // other (MainActivity).
        val allowedHost = if (labHttpsCa != null) labHttpsHost else ""
        // A measure build never looks like a normal one (build-logic may have set
        // "-screenshots" already).
        if (labHttpsCa != null) versionNameSuffix = (versionNameSuffix ?: "") + "-lab-https"
        buildConfigField("String", "LAB_HTTPS_HOST", "\"$allowedHost\"")
        manifestPlaceholders["framebindNetworkConfig"] =
            if (labHttpsCa != null) {
                "@xml/network_security_config_lab"
            } else {
                "@xml/network_security_config"
            }
    }

    buildTypes {
        // The manifest's android:memtagMode; see the comment there.
        debug {
            manifestPlaceholders["framebindMemtag"] = "sync"
        }
        release {
            manifestPlaceholders["framebindMemtag"] = "async"
            // Debug-signed so the release build can be installed locally for
            // measuring. Store signing is Milestone 4.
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

if (labHttpsCa != null) {
    val labResources = tasks.register<LabHttpsCaResources>("labHttpsCaResources") {
        certificate.set(file(labHttpsCa))
        template.set(file("lab-https/network_security_config_lab.xml"))
        outputDirectory.set(layout.buildDirectory.dir("generated/labHttpsCa/res"))
    }
    androidComponents.onVariants { variant ->
        variant.sources.res?.addGeneratedSourceDirectory(
            labResources,
            LabHttpsCaResources::outputDirectory,
        )
    }
}

dependencies {
    // HostActivity and the JNI bridge; `crates/framebind-gallery-android` is the native side.
    implementation(project(":host"))
    // The demo plugin's native half, which the gallery's Plugins page drives.
    implementation(project(":plugin-demo"))
    // The Live Updates plugin's native half, which the gallery's Plugins page drives.
    implementation(project(":plugin-live-update"))
    // The HTTPS plugin's Kotlin half, which the HTTPS card and the HTTPS lab screen drive.
    implementation(project(":plugin-https"))
    // The connectivity plugin's Kotlin half, which the Connectivity card follows.
    implementation(project(":plugin-connectivity"))
    // The file picker plugin's Kotlin half, which the File card picks a file with.
    implementation(project(":plugin-file-picker"))
    // The notifications plugin's Kotlin half, which the Notifications card drives.
    implementation(project(":plugin-notifications"))
    // The secure store plugin's Kotlin half, which the Secure store card drives.
    implementation(project(":plugin-secure-store"))
    // JUnit for the unit tests the plugin generates for the manifest's plugin entries.
    testImplementation("junit:junit:4.13.2")
}
