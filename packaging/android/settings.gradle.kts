// ArtCraft Launcher for Android: a NativeActivity APK around the Rust launcher
// (apps/artcraft-launcher-android). `package.sh` builds the Rust library with cargo-ndk into
// app/src/main/jniLibs first; Gradle only packages and signs.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "artcraft-launcher-android"
include(":app")
