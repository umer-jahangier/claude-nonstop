#!/bin/sh
# Makes what a release carries for macOS out of the two builds, one for each kind of Mac: the notch
# program, and the app as a bundle with its icon.
#
#   sh app/mac/bundle.sh <build for Intel> <build for Apple silicon> <folder for the result>
set -eu
intel=$1
apple=$2
out=$3
here=$(dirname "$0")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -n 1)

rm -rf "$out"
app="$out/claude-nonstop.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
lipo -create "$intel/claude-nonstop-notch" "$apple/claude-nonstop-notch" -output "$out/claude-nonstop-notch"
lipo -create "$intel/claude-nonstop-app" "$apple/claude-nonstop-app" -output "$app/MacOS/claude-nonstop-app"

icons=$(mktemp -d)/icon.iconset
mkdir -p "$icons"
for size in 16 32 128 256; do
	sips -z $size $size "$here/../icon.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
	sips -z $((size * 2)) $((size * 2)) "$here/../icon.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Resources/icon.icns"

cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key><string>claude-nonstop</string>
	<key>CFBundleDisplayName</key><string>claude-nonstop</string>
	<key>CFBundleIdentifier</key><string>dev.claude-nonstop.app</string>
	<key>CFBundleVersion</key><string>$version</string>
	<key>CFBundleShortVersionString</key><string>$version</string>
	<key>CFBundleExecutable</key><string>claude-nonstop-app</string>
	<key>CFBundleIconFile</key><string>icon</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>LSMinimumSystemVersion</key><string>12.0</string>
	<key>NSHighResolutionCapable</key><true/>
	<key>NSAppTransportSecurity</key>
	<dict><key>NSAllowsLocalNetworking</key><true/></dict>
</dict>
</plist>
PLIST

# Apple silicon runs nothing without a signature. This one names nobody: it only says that the
# file is whole (native/spec/install.md).
codesign --force --sign - "$out/claude-nonstop-notch"
codesign --force --sign - "$out/claude-nonstop.app"
