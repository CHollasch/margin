#!/bin/bash
# Makes target/macos/Margin.app and a disk image, for both Apple and Intel Macs.
#   packaging/macos/build.sh
# Set SIGN_IDENTITY to a "Developer ID Application" certificate to sign for other people's Macs.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/macos app=$out/Margin.app
export MACOSX_DEPLOYMENT_TARGET=12.0

for arch in aarch64 x86_64; do
  rustup target add $arch-apple-darwin >/dev/null 2>&1 || true
  cargo build --release -p margin --target $arch-apple-darwin
done

rm -rf "$out" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out/margin.iconset" "$out/image"
lipo -create -output "$app/Contents/MacOS/margin" target/{aarch64,x86_64}-apple-darwin/release/margin
sed "s/VERSION/$version/" packaging/macos/Info.plist > "$app/Contents/Info.plist"
for size in 16 32 128 256 512; do
  sips -z $size $size packaging/macos/icon.png --out "$out/margin.iconset/icon_${size}x$size.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) packaging/macos/icon.png --out "$out/margin.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$out/margin.iconset" -o "$app/Contents/Resources/margin.icns"
if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi

cp -R "$app" "$out/image/" && ln -s /Applications "$out/image/Applications"
hdiutil create -quiet -volname Margin -srcfolder "$out/image" -ov -format UDZO "target/Margin-$version.dmg"
echo "target/Margin-$version.dmg"
