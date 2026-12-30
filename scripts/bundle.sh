#!/usr/bin/env bash
# Builds "Worship Badi.app", its .dmg and its debug files (Worship-Badi-<version>-<target>.dSYM) in target/bundle/,
# for one kind of processor a run:
#
#   scripts/bundle.sh                 this Mac's
#   scripts/bundle.sh --arch arm64    Worship-Badi-<version>-macos-apple-silicon.dmg
#   scripts/bundle.sh --arch x86_64   Worship-Badi-<version>-macos-intel.dmg
#
# Environment (all optional):
#   BUNDLE_ID       bundle identifier (default org.worshipbadi.WorshipBadi; changing it later
#                   makes macOS treat the app as a different one)
#   BUILD_NUMBER    CFBundleVersion (default: the Cargo.toml version)
#   SIGN_IDENTITY   e.g. "Developer ID Application: Name (TEAMID)"; ad hoc when unset
#   NOTARY_PROFILE  a `xcrun notarytool store-credentials` profile; notarizes the dmg when set
#
# Needs only the Xcode command-line tools and rustup.
set -euo pipefail

cd "$(dirname "$0")/.."

NAME="Worship Badi"
EXE=worship-badi
BUNDLE_ID=${BUNDLE_ID:-org.worshipbadi.WorshipBadi}
# GPUI registers the URL scheme only on macOS 12 or later (its shaders are compiled at run time and
# set no version); building the binary for the same version keeps the two in agreement.
MIN_MACOS=12.0
export MACOSX_DEPLOYMENT_TARGET=$MIN_MACOS

HOST=$(rustc -vV | sed -n 's/^host: //p')
case "$*" in
  "") TARGET=$HOST ;;
  "--arch arm64") TARGET=aarch64-apple-darwin ;;
  "--arch x86_64") TARGET=x86_64-apple-darwin ;;
  *) echo "usage: $0 [--arch arm64|x86_64]" >&2; exit 2 ;;
esac
# src/operator/intel_mac.rs names the Apple silicon file to the operator.
case $TARGET in
  aarch64-*) FOR_MAC=macos-apple-silicon ;;
  *) FOR_MAC=macos-intel ;;
esac

step() { printf '\n==> %s\n' "$*"; }

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
BUILD_NUMBER=${BUILD_NUMBER:-$VERSION}
HOLDER=$(sed -n 's/^Copyright (c) //p' NOTICES.md | head -n1)
[[ -n $VERSION && -n $HOLDER ]] || { echo "can't read the version from Cargo.toml or the holder from NOTICES.md" >&2; exit 1; }

OUT=target/bundle
APP="$OUT/$NAME.app"
DMG="$OUT/Worship-Badi-$VERSION-$FOR_MAC.dmg"

step "Building release for $TARGET"
if [[ $TARGET == "$HOST" ]]; then
  # Not with --target: this way `cargo build --release` and this script share one build.
  cargo build --release
  BIN="target/release/$EXE"
else
  rustup target add "$TARGET"
  cargo build --release --target "$TARGET"
  BIN="target/$TARGET/release/$EXE"
fi
# The binary has no symbol names; crash.log's frames are named from these.
mkdir -p "$OUT"
DSYM="$OUT/Worship-Badi-$VERSION-$TARGET.dSYM"
rm -rf "$DSYM"
cp -RL "$BIN.dSYM" "$DSYM"

step "Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$EXE"
cp assets/icon/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
# The credits for the font and the libraries in the app go wherever the app goes.
cp LICENSE NOTICES.md THIRD-PARTY-LICENSES.txt "$APP/Contents/Resources/"
# en.lproj stays empty: English comes from Info.plist itself, and the folder only tells macOS that English is one
# of the app's languages.
cp -R assets/lproj/. "$APP/Contents/Resources/"
mkdir -p "$APP/Contents/Resources/en.lproj"
for strings in "$APP"/Contents/Resources/*.lproj/InfoPlist.strings; do plutil -lint -s "$strings"; done
cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key>
  <array><string>en</string><string>fil</string><string>es</string><string>pt-BR</string><string>ko</string><string>id</string></array>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleExecutable</key><string>$EXE</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUILD_NUMBER</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright © $HOLDER. GNU GPL, version 3.</string>
  <key>NSMicrophoneUsageDescription</key><string>The Sermon Listener listens for the Bible references the preacher says. Audio is recognized on this Mac only; nothing is recorded or sent.</string>
  <key>NSAppleEventsUsageDescription</key><string>Worship Badi uses PowerPoint on this Mac to make slides from the presentations you add. Nothing is sent anywhere.</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>The Sermon Listener turns the sermon into text on this Mac to find Bible references. Recognition runs on the device; nothing is recorded or sent.</string>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>$BUNDLE_ID.command</string>
      <key>CFBundleURLSchemes</key><array><string>worshipbadi</string></array>
    </dict>
  </array>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Worship Badi service package</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Owner</string>
      <key>LSItemContentTypes</key><array><string>org.worshipbadi.service</string></array>
    </dict>
  </array>
  <key>UTExportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>org.worshipbadi.service</string>
      <key>UTTypeDescription</key><string>Worship Badi service package</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>wbservice</string></array></dict>
    </dict>
  </array>
</dict>
</plist>
EOF
plutil -lint -s "$APP/Contents/Info.plist"

# The one hardened-runtime exception is the microphone, for the Sermon Listener; playback, Metal and file dialogs
# need none.
ENTITLEMENTS=scripts/entitlements.plist
if [[ -n ${SIGN_IDENTITY:-} ]]; then
  step "Signing with \"$SIGN_IDENTITY\" (hardened runtime)"
  codesign --deep --force --options runtime --entitlements "$ENTITLEMENTS" --timestamp --sign "$SIGN_IDENTITY" "$APP"
  signed_as=$SIGN_IDENTITY
else
  step "Signing ad hoc (SIGN_IDENTITY not set)"
  codesign --deep --force --options runtime --entitlements "$ENTITLEMENTS" --sign - "$APP"
  signed_as="ad hoc"
  echo "Ad-hoc signed: Gatekeeper will warn when this app is opened on another Mac"
  echo "(right-click → Open, or System Settings → Privacy & Security → Open Anyway)."
fi

step "Creating $DMG"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$APP" "$stage/"
ln -s /Applications "$stage/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "$NAME" -srcfolder "$stage" -fs HFS+ -format ULMO -ov "$DMG"
if [[ -n ${SIGN_IDENTITY:-} ]]; then
  codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG"
fi

notarized=no
if [[ -n ${NOTARY_PROFILE:-} ]]; then
  [[ -n ${SIGN_IDENTITY:-} ]] || { echo "NOTARY_PROFILE needs SIGN_IDENTITY: Apple won't notarize ad-hoc code" >&2; exit 1; }
  step "Notarizing (profile $NOTARY_PROFILE); this usually takes a few minutes"
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
  notarized=yes
else
  step "Skipping notarization (NOTARY_PROFILE not set)"
fi

step "Verifying"
codesign --verify --deep --strict --verbose=2 "$APP"
gatekeeper="not checked (ad hoc)"
if [[ -n ${SIGN_IDENTITY:-} ]]; then
  # Reported, not fatal: a Developer ID app that isn't notarized yet is expected to be rejected.
  if spctl -a -vv "$APP"; then gatekeeper=accepted; else gatekeeper=REJECTED; fi
fi

cat <<EOF

---------------------------------------------------------------
 $NAME $VERSION ($BUILD_NUMBER)
 App           $APP
 Disk image    $DMG ($(du -h "$DMG" | cut -f1 | tr -d ' '))
 Debug files   $DSYM
 Architecture  $(lipo -archs "$APP/Contents/MacOS/$EXE")
 Bundle id     $BUNDLE_ID
 Min macOS     $MIN_MACOS
 Signed        $signed_as
 codesign      verified (--deep --strict)
 Gatekeeper    $gatekeeper
 Notarized     $notarized
---------------------------------------------------------------
EOF
