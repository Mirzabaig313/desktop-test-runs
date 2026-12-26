// AGP as the native twin. The Compose compiler plugin's version is the Kotlin version AGP 9.5.1
// brings as its built-in Kotlin (2.2.10); the two must match.
plugins {
    id("com.android.application") version "9.5.1" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10" apply false
}
