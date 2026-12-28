import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The demo plugin's Kotlin half, channel "framebind.demo". Rust half: `framebind-plugin-demo`.
plugins {
    id("com.android.library")
}

android {
    namespace = "dev.framebind.plugin.demo"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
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

// Files the tests read as text are inputs, so that editing one runs the tests again.
tasks.withType<Test>().configureEach {
    inputs.file(layout.projectDirectory.file("../../../docs/guides/writing-a-plugin.md"))
        .withPropertyName("pluginGuide")
        .withPathSensitivity(PathSensitivity.NAME_ONLY)
    inputs.dir(layout.projectDirectory.dir("src/main"))
        .withPropertyName("mainSources")
        .withPathSensitivity(PathSensitivity.RELATIVE)
}

dependencies {
    // `api`: an app that lists DemoPlugin sees it as a `Plugin`.
    api(project(":host"))

    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
