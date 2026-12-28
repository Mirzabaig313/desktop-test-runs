import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val allowScreenshots = providers.gradleProperty("framebind.allowScreenshots").orNull == "true"

val labHttpsCa: String? = providers.gradleProperty("framebind.labHttpsCa").orNull

val labHttpsHost = "localhost:8443"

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
        buildConfigField("boolean", "ALLOW_SCREENSHOTS", allowScreenshots.toString())
        if (allowScreenshots) {
            versionNameSuffix = "-screenshots"
        }
        if (labHttpsCa != null) versionNameSuffix = (versionNameSuffix ?: "") + "-lab-https"
        val allowedHost = if (labHttpsCa != null) labHttpsHost else ""
        buildConfigField("String", "LAB_HTTPS_HOST", "\"$allowedHost\"")
        manifestPlaceholders["framebindNetworkConfig"] =
            if (labHttpsCa != null) {
                "@xml/network_security_config_lab"
            } else {
                "@xml/network_security_config"
            }
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    sourceSets.getByName("main").assets.srcDir(rootProject.file("../../android/gallery/src/main/assets"))

    buildFeatures {
        buildConfig = true
        compose = true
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

if (labHttpsCa != null) {
    val labResources = tasks.register<LabHttpsCaResources>("labHttpsCaResources") {
        certificate.set(file(labHttpsCa))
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

tasks.withType<Test>().configureEach {
    inputs.dir(rootProject.file("../../crates/framebind-widgets/src"))
        .withPropertyName("framebindWidgetSources").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir(rootProject.file("../../crates/framebind-look-glass/src"))
        .withPropertyName("framebindLookGlassSources").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir(rootProject.file("../../crates/framebind-gallery/src"))
        .withPropertyName("framebindGallerySources").withPathSensitivity(PathSensitivity.RELATIVE)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.06.01"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    testImplementation("junit:junit:4.13.2")
}
