#!/bin/bash
# Run on a Mac with Xcode command line tools. TARGET can select either Mac architecture.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=12.0
target=${TARGET:-$(rustc -vV | awk '/^host:/ {print $2}')}
case "$target" in
  aarch64-apple-darwin|x86_64-apple-darwin) ;;
  *) echo "Unsupported macOS target: $target" >&2; exit 1 ;;
esac
out=${CARGO_TARGET_DIR:-target}
cargo build --release --locked --target "$target" --target-dir "$out"
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/Raccoon Island.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/icon.iconset"
install -m 755 "$out/$target/release/raccoon-island" "$contents/MacOS/"
cp THIRD-PARTY-NOTICES "$contents/Resources/"
for points in 16 32 128 256 512; do
    sips -z "$points" "$points" assets/icon.png --out "$stage/icon.iconset/icon_${points}x${points}.png" >/dev/null
    sips -z "$((points*2))" "$((points*2))" assets/icon.png --out "$stage/icon.iconset/icon_${points}x${points}@2x.png" >/dev/null
done
iconutil -c icns "$stage/icon.iconset" -o "$contents/Resources/icon.icns"
cat > "$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>io.github.lydia630.raccoon-island</string>
  <key>CFBundleExecutable</key><string>raccoon-island</string>
  <key>CFBundleName</key><string>Raccoon Island</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>读取当前歌曲并响应你点击的播放器控制。</string>
</dict></plist>
EOF
plutil -lint "$contents/Info.plist"
# Local ad-hoc signing only. A distributed release requires Developer ID and notarization.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
archive="$out/raccoon-island-$version-$target.zip"
ditto -c -k --keepParent "$app" "$archive"
echo "$archive"
