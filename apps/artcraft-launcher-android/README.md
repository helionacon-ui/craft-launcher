# ArtCraft Launcher for Android

The launcher's own interface (`crates/ui-egui`) on Android phones and tablets, built for and
checked against the **Samsung Galaxy A54** and the **Samsung Galaxy Tab S9 FE**.

| | Galaxy A54 | Galaxy Tab S9 FE |
|---|---|---|
| Screen (portrait) | ≈ 412 × 892 dp | ≈ 800 × 1280 dp |
| Layout | Phone: zoom 0.85, 48 dp tap targets | Tablet: as on the desktop, 44 dp targets |
| APK | `artcraft-launcher-<v>-android-aarch64.apk` | the same |

## jnseLauncher

The same launcher, built with `--features jnse` (`EDITION=jnse packaging/android/package.sh`), as
its own app on the device (`com.getartcraft.jnselauncher`, shown as **jnseLauncher**): it lists
only the Craft Apps that have an Android build (`backend::ANDROID_BUILDS`: PdfCraft, LightCraft,
SolidCraft so far), each with its APK to install. The other apps stay in its Hidden list.

## What it does

- Lists the Craft App Suite from the signed catalog, with each app's latest release from GitHub.
- Offers each app's **Android build** (`<app>-<version>-android-aarch64.apk`) where its release
  ships one; tapping it hands the APK to Android, which downloads and installs it.
- Android's Back closes dialogs and pages (Escape on the desktop); the keyboard rises with text
  fields; the layout keeps clear of the status and navigation bars and reflows on rotation.

What it does not do (yet): install apps silently, update itself, tray, login items, desktop
shortcuts. Android allows none of these to an app without the system's installer.

## Build

```sh
packaging/android/package.sh            # → dist/artcraft-launcher-<v>-android-{aarch64,x86_64}.apk
PROFILE=debug packaging/android/package.sh
```

Needs the Android SDK and NDK, `rustup target add aarch64-linux-android x86_64-linux-android`,
`cargo install cargo-ndk`, Gradle 8.9+ and ImageMagick. CI: `.github/workflows/android.yml`
builds on every push to `android` and publishes on a tag `android-v*`.

## Preview on the desktop

```sh
cargo run -p artcraft-launcher-android -- --device a54
cargo run -p artcraft-launcher-android -- --device tab-s9-fe --landscape
```

## Install on the device

Download the APK (from the workflow's artifact or the release), open it on the phone or tablet,
and allow "Install unknown apps" for the browser or Files app when Android asks.
