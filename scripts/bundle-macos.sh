#!/bin/sh
# Builds dist/Wardlight.app (with the app icon) and dist/Wardlight-<version>-macos.dmg.
#
#   scripts/bundle-macos.sh                  # this Mac's architecture
#   scripts/bundle-macos.sh --universal      # Apple silicon + Intel (what releases ship)
#   scripts/bundle-macos.sh --version 0.2.0  # override the version in Info.plist
#
# The app is ad-hoc signed. That's enough to run what you built yourself;
# a downloaded copy needs Developer ID signing and notarization, or a
# one-time `xattr -dr com.apple.quarantine /Applications/Wardlight.app`.
set -eu
cd "$(dirname "$0")/.."

universal=0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
while [ $# -gt 0 ]; do
    case "$1" in
        --universal) universal=1 ;;
        --version) version="$2"; shift ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

# Without Xcode's Metal toolchain, GPUI compiles its shaders at launch instead.
features=""
if ! xcrun metal --version >/dev/null 2>&1; then
    features="--features gpui/runtime_shaders"
    echo "no Metal toolchain: shaders will compile at launch" >&2
fi

if [ "$universal" = 1 ]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
    # shellcheck disable=SC2086
    cargo build --release -p wardlight $features --target aarch64-apple-darwin
    # shellcheck disable=SC2086
    cargo build --release -p wardlight $features --target x86_64-apple-darwin
    mkdir -p target/universal
    lipo -create -output target/universal/wardlight \
        target/aarch64-apple-darwin/release/wardlight target/x86_64-apple-darwin/release/wardlight
    bin=target/universal/wardlight
else
    # shellcheck disable=SC2086
    cargo build --release -p wardlight $features
    bin=target/release/wardlight
fi

app=dist/Wardlight.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/wardlight"
cp assets/icon/macos/Wardlight.icns "$app/Contents/Resources/Wardlight.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Wardlight</string>
    <key>CFBundleDisplayName</key><string>Wardlight</string>
    <key>CFBundleIdentifier</key><string>dev.wardlight.Wardlight</string>
    <key>CFBundleExecutable</key><string>wardlight</string>
    <key>CFBundleIconFile</key><string>Wardlight</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
    <key>NSAppleEventsUsageDescription</key><string>Wardlight opens your servers in your terminal app.</string>
    <key>NSHumanReadableCopyright</key><string>MIT OR Apache-2.0</string>
</dict>
</plist>
EOF
codesign --force --sign - "$app"

dmg="dist/Wardlight-$version-macos.dmg"
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname Wardlight -srcfolder "$stage" -ov -format UDZO "$dmg"
rm -rf "$stage"
echo "$app"
echo "$dmg"
