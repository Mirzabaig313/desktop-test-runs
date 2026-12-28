import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("dev.framebind.app")
}

// The certificate of the HTTPS plugin's test server, for builds that measure the plugin
// (`scripts/build-android.sh release --lab-https-ca <pem>`). Without it the plugin may reach no
// host.
val labHttpsCa: String? = providers.gradleProperty("framebind.labHttpsCa").orNull

// A TLS server on the computer, reached through `adb reverse`. `MEASURE_HOST` in
// crates/framebind-gallery and the Compose app in benchmarks/ have the same value.
val labHttpsHost = "localhost:8443"

/**
 * Adds the certificate and `lab-https/network_security_config_lab.xml`, which trusts it for
 * `localhost` only. The Compose app in benchmarks/ has the same class, and its `HttpsModelTest`
 * compares the two.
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
        // Empty means that the plugin may reach no host.
        val allowedHost = if (labHttpsCa != null) labHttpsHost else ""
        // Tells a measure build apart. build-logic may already have set "-screenshots".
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
        // The manifest says what these do.
        debug {
            manifestPlaceholders["framebindMemtag"] = "sync"
        }
        release {
            manifestPlaceholders["framebindMemtag"] = "async"
            // Signed with the debug key, so that the release build can be installed for measuring.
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
    implementation(project(":host"))
    implementation(project(":plugin-demo"))
    implementation(project(":plugin-live-update"))
    implementation(project(":plugin-https"))
    implementation(project(":plugin-connectivity"))
    implementation(project(":plugin-file-picker"))
    implementation(project(":plugin-notifications"))
    implementation(project(":plugin-secure-store"))
    // The Framebind plugin generates unit tests for the plugin entries.
    testImplementation("junit:junit:4.13.2")
}
