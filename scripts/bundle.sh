#!/usr/bin/env bash
# Builds "Worship Badi.app", a .dmg and the debug files (Worship-Badi-<version>-<target>.dSYM) in target/bundle/.
#
#   scripts/bundle.sh               host architecture
#   scripts/bundle.sh --universal   Apple silicon + Intel in one binary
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

universal=false
case "${1:-}" in
  "") ;;
  --universal) universal=true ;;
  *) echo "usage: $0 [--universal]" >&2; exit 2 ;;
esac

step() { printf '\n==> %s\n' "$*"; }

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
BUILD_NUMBER=${BUILD_NUMBER:-$VERSION}
HOLDER=$(sed -n 's/^Copyright (c) //p' LICENSE | head -n1)   # "2026 Some Name"
[[ -n $VERSION && -n $HOLDER ]] || { echo "can't read the version from Cargo.toml or the holder from LICENSE" >&2; exit 1; }

OUT=target/bundle
APP="$OUT/$NAME.app"
DMG="$OUT/$NAME $VERSION.dmg"

# --- 1. Build -------------------------------------------------------------------------------
if $universal; then
  targets=(aarch64-apple-darwin x86_64-apple-darwin)
  installed=$(rustup target list --installed)
  for t in "${targets[@]}"; do
    if ! grep -qx "$t" <<<"$installed"; then
      step "Adding Rust target $t to the pinned toolchain (rustup target add)"
      rustup target add "$t"
    fi
  done
  bins=()
  for t in "${targets[@]}"; do
    step "Building release for $t"
    cargo build --release --target "$t"
    bins+=("target/$t/release/$EXE")
  done
  BIN="$OUT/$EXE.universal"
  mkdir -p "$OUT"
  lipo -create -output "$BIN" "${bins[@]}"
else
  step "Building release for $(uname -m)"
  cargo build --release
  BIN="target/release/$EXE"
  bins=("$BIN")
fi
# The binary has no symbol names; crash.log frames are named from these (docs/release.md#crash-logs).
mkdir -p "$OUT"
dsyms=()
for bin in "${bins[@]}"; do
  t=$(basename "$(dirname "$(dirname "$bin")")")
  [[ $t == *-apple-darwin ]] || t=$(rustc -vV | sed -n 's/^host: //p')
  dsym="$OUT/Worship-Badi-$VERSION-$t.dSYM"
  rm -rf "$dsym"
  cp -RL "$bin.dSYM" "$dsym"
  dsyms+=("$dsym")
done

# --- 2. Assemble the .app -------------------------------------------------------------------
step "Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$EXE"
cp assets/icon/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
# NOTICES.md credits the Bible and the hymns the app holds: it goes wherever the app goes.
cp LICENSE NOTICES.md "$APP/Contents/Resources/"
# Translated permission texts and file type name. en.lproj stays empty: English comes from Info.plist itself, and the
# folder only tells macOS that English is one of the app's languages (docs/agents/i18n.md).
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
  <key>NSHumanReadableCopyright</key><string>Copyright © $HOLDER. MIT License.</string>
  <key>NSMicrophoneUsageDescription</key><string>The Sermon Listener listens for the Bible references the preacher says. Audio is recognized on this Mac only; nothing is recorded or sent.</string>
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

# --- 3. Sign --------------------------------------------------------------------------------
# The app isn't sandboxed. Its one hardened-runtime exception is the microphone, for the Sermon
# Listener (scripts/entitlements.plist); playback, Metal and file dialogs need none.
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

# --- 4. Disk image --------------------------------------------------------------------------
step "Creating $DMG"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$APP" "$stage/"
ln -s /Applications "$stage/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "$NAME" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$DMG"
if [[ -n ${SIGN_IDENTITY:-} ]]; then
  codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG"
fi

# --- 5. Notarize ----------------------------------------------------------------------------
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

# --- 6. Verify ------------------------------------------------------------------------------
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
 Debug files   ${dsyms[*]}
 Architectures $(lipo -archs "$APP/Contents/MacOS/$EXE")
 Bundle id     $BUNDLE_ID
 Min macOS     $MIN_MACOS
 Signed        $signed_as
 codesign      verified (--deep --strict)
 Gatekeeper    $gatekeeper
 Notarized     $notarized
---------------------------------------------------------------
EOF
