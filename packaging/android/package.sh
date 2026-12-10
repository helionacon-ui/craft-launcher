#!/usr/bin/env bash
# Builds ArtCraft Launcher for Android into dist/:
#   artcraft-launcher-<version>-android-aarch64.apk   (Galaxy A54, Galaxy Tab S9 FE, other ARM64)
#   artcraft-launcher-<version>-android-x86_64.apk    (the emulator)
#
# Needs: the Android SDK (ANDROID_HOME) with an NDK (ANDROID_NDK_HOME), Rust's
# aarch64-linux-android and x86_64-linux-android targets, cargo-ndk, Gradle 8.9+ and ImageMagick.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
here="$root/packaging/android"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
dist="$root/dist"
profile="${PROFILE:-release}"
# EDITION=jnse builds jnseLauncher: the launcher with only the apps that have an Android build.
edition="${EDITION:-artcraft}"
case "$edition" in
    artcraft) slug="artcraft-launcher"; app_id="com.getartcraft.launcher"; app_name="ArtCraft Launcher"; features=() ;;
    jnse) slug="jnse-launcher"; app_id="com.getartcraft.jnselauncher"; app_name="jnseLauncher"; features=(--features jnse) ;;
    *) echo "unknown EDITION $edition" >&2; exit 2 ;;
esac

echo "$app_name $version for Android ($profile)"

# 1. The Rust library, for each processor, straight into the APK's jniLibs.
rm -rf "$here/app/src/main/jniLibs"
cargo_args=(--locked -p artcraft-launcher-android --lib "${features[@]}")
[[ "$profile" == "release" ]] && cargo_args+=(--release)
(cd "$root" && cargo ndk --platform 26 -t arm64-v8a -t x86_64 -o "$here/app/src/main/jniLibs" build "${cargo_args[@]}")

# 2. The launcher's own icon at every Android density.
for pair in mdpi:48 hdpi:72 xhdpi:96 xxhdpi:144 xxxhdpi:192; do
    density="${pair%%:*}"; size="${pair##*:}"
    mkdir -p "$here/app/src/main/res/mipmap-$density"
    convert "$root/assets/app-icon/artcraft-launcher-1024.png" -resize "${size}x${size}" "$here/app/src/main/res/mipmap-$density/ic_launcher.png"
done

# 3. Package and sign. Without a release keystore (ANDROID_KEYSTORE_FILE), the APK is signed with
# the Android debug key, which Gradle only creates for debug builds: make it here if it's missing.
# A new debug key means an APK that can't update one signed with another key (uninstall first).
if [[ -z "${ANDROID_KEYSTORE_FILE:-}" ]]; then
    debug_keystore="${ANDROID_USER_HOME:-$HOME/.config/.android}/debug.keystore"
    [[ -f "$HOME/.android/debug.keystore" && ! -f "$debug_keystore" ]] && debug_keystore="$HOME/.android/debug.keystore"
    if [[ ! -f "$debug_keystore" ]]; then
        mkdir -p "$(dirname "$debug_keystore")"
        keytool -genkeypair -v -keystore "$debug_keystore" -storepass android -keypass android \
            -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
            -dname "CN=Android Debug,O=Android,C=US" >/dev/null
        echo "No release keystore: signed with a new debug key ($debug_keystore)"
    fi
fi
gradle_task="assembleRelease"
[[ "$profile" != "release" ]] && gradle_task="assembleDebug"
(cd "$here" && gradle --no-daemon -PlauncherVersion="$version" -PappId="$app_id" -PappName="$app_name" ":app:$gradle_task")

# 4. Named as the launcher's other release files.
mkdir -p "$dist"
kind="$([[ "$profile" == "release" ]] && echo release || echo debug)"
for pair in arm64-v8a:aarch64 x86_64:x86_64; do
    abi="${pair%%:*}"; arch="${pair##*:}"
    apk="$(ls "$here/app/build/outputs/apk/$kind/"*"$abi"*.apk | head -1)"
    cp "$apk" "$dist/$slug-$version-android-$arch.apk"
done
(cd "$dist" && sha256sum "$slug"-*-android-*.apk | tee "SHA256SUMS-$slug-android.txt")
