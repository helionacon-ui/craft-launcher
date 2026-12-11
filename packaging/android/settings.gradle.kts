// ArtCraft Launcher for Android: a NativeActivity APK around the Rust launcher
// (apps/artcraft-launcher-android). `package.sh` builds the Rust library with cargo-ndk into
// app/src/main/jniLibs first; Gradle only packages and signs.
pluginManagement {
    repositories {
        google()
        // Google's mirror of Maven Central first: Maven Central itself answers CI runners with
        // "429 Too Many Requests" at busy hours.
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        // Google's mirror of Maven Central first: Maven Central itself answers CI runners with
        // "429 Too Many Requests" at busy hours.
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
    }
}
rootProject.name = "artcraft-launcher-android"
include(":app")
