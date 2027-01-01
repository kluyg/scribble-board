#!/bin/sh
# Builds the app for TestFlight, without a certificate: archive.sh <result.xcarchive> <build number>
#
# The upload signs it. Signing it here too would make another development certificate at Apple
# each time, until there can't be any more.
set -eu
cd "$(dirname "$0")"
log="$(mktemp)"
xcodebuild archive -project ScribbleBoard.xcodeproj -scheme ScribbleBoard \
    -destination "generic/platform=iOS" -archivePath "$1" \
    CODE_SIGNING_ALLOWED=NO CURRENT_PROJECT_VERSION="$2" > "$log" 2>&1 || {
    grep -E "error:|FAILED" "$log"
    exit 1
}
# The upload keeps what the app may do only if it is written down in a signature. Without
# these, the widgets couldn't see the notes.
app="$1/Products/Applications/ScribbleBoard.app"
codesign --force --sign - --entitlements Widgets/ScribbleBoardWidgets.entitlements \
    "$app/PlugIns/ScribbleBoardWidgets.appex"
codesign --force --sign - --entitlements App/ScribbleBoard.entitlements "$app"
for part in "$app" "$app/PlugIns/ScribbleBoardWidgets.appex"; do
    codesign --display --entitlements - --xml "$part" 2>/dev/null | grep -q "group.io.github.kluyg.scribbleboard"
    plutil -p "$part/Info.plist" | grep -E "CFBundleIdentifier|CFBundleVersion|CFBundleShortVersionString"
done
