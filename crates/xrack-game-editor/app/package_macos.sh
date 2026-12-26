#!/bin/bash
# Build a relocatable, locally signed development app from Bazel runfiles.
set -euo pipefail
if [[ $# != 4 || -z $4 ]]; then
    echo "Usage: bazel run //crates/xrack-game-editor:package_macos -- OUTPUT_DIRECTORY" >&2
    exit 2
fi
runfiles="${RUNFILES_DIR:-$0.runfiles}"
binary="$runfiles/$1"
logo="$runfiles/$2"
notice="$runfiles/$3"
out="$4"
if [[ "$out" != /* ]]; then
    out="${BUILD_WORKING_DIRECTORY:?Missing launch directory}/$out"
fi
destination="$out/XRack Studio.app"
if [[ -e "$destination" || -L "$destination" ]]; then
    echo "Choose an output directory without an existing XRack Studio.app" >&2
    exit 1
fi
mkdir -p "$out"
stage=$(mktemp -d "$out/.studio.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
app="$stage/XRack Studio.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/Studio.iconset"
cp -L "$binary" "$app/Contents/MacOS/xrack-studio"
chmod u+w "$app/Contents/MacOS/xrack-studio"
cp -L "$notice" "$app/Contents/Resources/mimalloc.txt"
cp -L "$logo" "$stage/Studio.iconset/icon_256x256.png"
cp -L "$logo" "$stage/Studio.iconset/icon_128x128@2x.png"
/usr/bin/iconutil -c icns "$stage/Studio.iconset" -o "$app/Contents/Resources/Studio.icns"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>XRack Studio</string>
<key>CFBundleIdentifier</key><string>dev.xrack.studio</string>
<key>CFBundleExecutable</key><string>xrack-studio</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.16.0</string>
<key>CFBundleIconFile</key><string>Studio.icns</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
/usr/bin/plutil -lint "$app/Contents/Info.plist"
/usr/bin/codesign --force --sign - --timestamp=none "$app"
/usr/bin/codesign --verify --strict "$app"
mv -n "$app" "$out/"
[[ ! -d "$app" ]]
printf '%s\n' "$destination"
