#!/usr/bin/env bash
# Builds and verifies the single Universal macOS release DMG.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd -P)"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "package-macos-release: macOS is required" >&2
  exit 1
fi
if [[ "$#" -ne 0 ]]; then
  echo "usage: ./scripts/package-macos-release.sh" >&2
  exit 2
fi

installed_targets="$(rustup target list --installed)"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  if ! grep -qx "$target" <<<"$installed_targets"; then
    echo "package-macos-release: missing Rust target $target" >&2
    exit 1
  fi
done

# Formal releases must keep the certificate already used by published Kiri.
# Development packaging may select a different local identity independently.
export KIRI_SIGNING_IDENTITY="${KIRI_SIGNING_IDENTITY:-$(cat "$SCRIPT_DIR/macos-release-identity.txt")}"

cd "$PROJECT_DIR"
release_user="$(id -un)"
release_user_home="$(
  /usr/bin/dscl . -read "/Users/$release_user" NFSHomeDirectory |
    awk '$1 == "NFSHomeDirectory:" { print $2; exit }'
)"
[[ -n "$release_user_home" ]] || {
  echo "package-macos-release: could not resolve the current user home directory" >&2
  exit 1
}
updater_key_path="${KIRI_UPDATER_KEY_PATH:-$release_user_home/Library/Application Support/Kiri Release Signing/updater.key}"
[[ -f "$updater_key_path" ]] || {
  echo "package-macos-release: updater signing key is missing" >&2
  exit 1
}
updater_key_password="$(security find-generic-password \
  -s io.yuxino.kiri.updater-signing \
  -a "$release_user" \
  -w)"
[[ -n "$updater_key_password" ]] || {
  echo "package-macos-release: updater signing password is missing from Keychain" >&2
  exit 1
}

TAURI_SIGNING_PRIVATE_KEY="$updater_key_path" \
TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$updater_key_password" \
  "$SCRIPT_DIR/package-app.sh" --target universal-apple-darwin --bundles app,dmg
unset updater_key_password

config_value() {
  node -e '
    const fs = require("node:fs");
    const config = JSON.parse(fs.readFileSync("src-tauri/tauri.conf.json", "utf8"));
    const value = process.argv[1].split(".").reduce((current, key) => current[key], config);
    process.stdout.write(String(value));
  ' "$1"
}

version="$(config_value version)"
expected_identifier="$(config_value identifier)"
expected_macos="$(config_value bundle.macOS.minimumSystemVersion)"
dmg="$PROJECT_DIR/src-tauri/target/universal-apple-darwin/release/bundle/dmg/kiri_${version}_universal.dmg"
updater_archive="$PROJECT_DIR/src-tauri/target/universal-apple-darwin/release/bundle/macos/kiri.app.tar.gz"
updater_signature="$updater_archive.sig"

[[ -f "$dmg" ]] || {
  echo "package-macos-release: expected DMG not found: $dmg" >&2
  exit 1
}
[[ -s "$updater_archive" && -s "$updater_signature" ]] || {
  echo "package-macos-release: signed updater archive or signature is missing" >&2
  exit 1
}

hdiutil verify "$dmg" >/dev/null
codesign --verify --verbose=2 "$dmg"

mount_dir="$(mktemp -d "${TMPDIR:-/tmp}/kiri-release-verify.XXXXXX")"
mounted_device=""
cleanup() {
  if [[ -n "$mounted_device" ]]; then
    hdiutil detach "$mounted_device" >/dev/null || true
  fi
  rmdir "$mount_dir" 2>/dev/null || true
}
trap cleanup EXIT

attach_output="$(hdiutil attach -readonly -nobrowse -mountpoint "$mount_dir" "$dmg")"
mounted_device="$(
  awk '$1 ~ /^\/dev\/disk[0-9]+s[0-9]+$/ { print $1; exit }' <<<"$attach_output"
)"
[[ -n "$mounted_device" ]] || {
  echo "package-macos-release: could not identify the mounted DMG device" >&2
  exit 1
}

app="$mount_dir/kiri.app"
executable="$app/Contents/MacOS/kiri"
[[ -d "$app" && -x "$executable" ]] || {
  echo "package-macos-release: DMG does not contain kiri.app" >&2
  exit 1
}
[[ -L "$mount_dir/Applications" && "$(readlink "$mount_dir/Applications")" == "/Applications" ]] || {
  echo "package-macos-release: DMG is missing its Applications link" >&2
  exit 1
}

architectures="$(lipo -archs "$executable")"
[[ "$(wc -w <<<"$architectures" | tr -d ' ')" == "2" ]] || {
  echo "package-macos-release: expected exactly two architectures, found: $architectures" >&2
  exit 1
}
for architecture in arm64 x86_64; do
  [[ " $architectures " == *" $architecture "* ]] || {
    echo "package-macos-release: missing $architecture slice" >&2
    exit 1
  }
  minimum="$(
    otool -arch "$architecture" -l "$executable" |
      awk '$1 == "cmd" && $2 == "LC_BUILD_VERSION" { build = 1; next }
           build && $1 == "minos" { print $2; exit }'
  )"
  [[ "$minimum" == "$expected_macos" ]] || {
    echo "package-macos-release: $architecture requires macOS $minimum, expected $expected_macos" >&2
    exit 1
  }
done

[[ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" == "$expected_identifier" ]]
[[ "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" == "$version" ]]
[[ "$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")" == "$expected_macos" ]]
codesign --verify --deep --strict --verbose=2 "$app"
ocr_helper="$app/Contents/MacOS/kiri-ocr"
ocr_engine="$app/Contents/MacOS/kiri-ocr-engine"
[[ -x "$ocr_helper" && -x "$ocr_engine" ]]
lipo "$ocr_helper" -verify_arch arm64 x86_64
lipo "$ocr_engine" -verify_arch arm64 x86_64
codesign --verify --strict "$ocr_helper"
codesign --verify --strict "$ocr_engine"
# Always run the host slice. On Apple Silicon also exercise Intel when
# Rosetta is available; Intel CI independently runs the pinned x64 sidecar.
for architecture in arm64 x86_64; do
  if /usr/bin/arch "-$architecture" /usr/bin/true >/dev/null 2>&1; then
    node src-tauri/ocr/runtime.mjs --smoke universal-apple-darwin "$app/Contents/Resources/ocr-runtime" "$ocr_helper" "$architecture"
  fi
done

requirement="$(
  codesign --display --requirements - "$app" 2>&1 |
    sed -n 's/^#*[[:space:]]*designated => //p'
)"
[[ -n "$requirement" && "$requirement" != cdhash\ * ]] || {
  echo "package-macos-release: app has an ad-hoc or unusable designated requirement" >&2
  exit 1
}

# A valid certificate alone does not preserve macOS privacy grants. Keep the
# public release on the same designated requirement as the installed app.
installed_app="/Applications/Kiri.app"
if [[ -d "$installed_app" ]]; then
  installed_requirement="$(
    codesign --display --requirements - "$installed_app" 2>&1 |
      sed -n 's/^#*[[:space:]]*designated => //p'
  )"
  if [[ -z "$installed_requirement" || "$installed_requirement" != "$requirement" ]]; then
    if [[ "${KIRI_ALLOW_IDENTITY_CHANGE:-0}" != "1" ]]; then
      echo "package-macos-release: packaged app does not match the installed Kiri signing identity" >&2
      echo "package-macos-release: set KIRI_SIGNING_IDENTITY to the installed certificate fingerprint" >&2
      exit 1
    fi
    echo "package-macos-release: warning: explicit signing identity migration requested" >&2
  fi
fi

echo "verified Universal macOS release: $dmg"
echo "verified signed updater assets: $updater_archive and $updater_signature"
echo "architectures: $architectures; minimum macOS: $expected_macos"
