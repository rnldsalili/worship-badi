# Release runbook

How to build, sign and ship `Worship Badi.app` and its `.dmg`. Everything is in [scripts/bundle.sh](../scripts/bundle.sh); read its header for the options.

## Build

1. Bump `version` in `Cargo.toml`. It becomes `CFBundleShortVersionString`, and `CFBundleVersion` unless `BUILD_NUMBER` is set.
2. Run `scripts/bundle.sh` (this Mac's architecture) or `scripts/bundle.sh --universal` (adds the Rust targets through rustup if missing).
3. Output goes to `target/bundle/`: `Worship Badi.app` and `Worship Badi <version>.dmg`. Both are ignored by git.

## Sign and notarize

- Ad hoc by default: Gatekeeper warns on other Macs (right-click → Open).
- Developer ID: set `SIGN_IDENTITY` to the certificate's name. It signs with the hardened runtime and [scripts/entitlements.plist](../scripts/entitlements.plist) (ad hoc too). Its one exception, `com.apple.security.device.audio-input`, lets the Sermon Listener use the microphone; without it the hardened runtime blocks capture. The app is not sandboxed.
- Notarize: store credentials once with `xcrun notarytool store-credentials <profile>`, then set `NOTARY_PROFILE=<profile>` together with `SIGN_IDENTITY`. The script submits the dmg, waits, and staples it.
- The summary at the end reports the codesign check and, for a real identity, `spctl`. A Developer ID build that isn't notarized yet is expected to be rejected by `spctl`.
- Unverified: real Developer ID signing, notarization and stapling have not been run (no credentials on the development Mac).

## Constraints

- **Minimum macOS 12.0.** GPUI compiles its Metal shaders for 12.0, so the script exports `MACOSX_DEPLOYMENT_TARGET=12.0` to keep the binary and `LSMinimumSystemVersion` in agreement.
- **Permissions:** the Info.plist carries `NSMicrophoneUsageDescription` and `NSSpeechRecognitionUsageDescription` (on-device only, nothing recorded or sent). macOS asks the first time the Sermon Listener starts; denied permissions are changed in System Settings → Privacy & Security. A `cargo run` binary has no Info.plist, so the listener refuses there with a notice ([listener](features/listener.md#recognition)).
- **Languages:** `CFBundleLocalizations` lists the six interface languages, so macOS offers the app a per-app language. The two usage descriptions stay English in the Info.plist; `assets/lproj/<code>.lproj/InfoPlist.strings` translate them (`en.lproj` is created empty), linted by `plutil` ([i18n](agents/i18n.md)).
- **URL scheme** `worshipbadi`: the Info.plist's `CFBundleURLTypes` registers it (name `<bundle id>.command`) for Stream Deck, Shortcuts and `open worshipbadi://next`. macOS learns it when the app is first opened or copied to Applications; a `cargo run` binary never receives URLs ([operator-access](features/operator-access.md)).
- **Bundle id** `org.worshipbadi.WorshipBadi` (override with `BUNDLE_ID`). Changing it after a release makes macOS treat the app as a different one.
- **No auto-update**, by design: an update must never interrupt a live service, and the app makes no network calls ([AGENTS.md](../AGENTS.md)). Users replace the app in Applications.
- Data and logs live outside the bundle (`~/Library/Application Support/worship-badi/`), so replacing the app keeps the library.

## App icon

The source is [assets/icon/icon.svg](../assets/icon/icon.svg) (the Waveform Cross mark). After changing it, render `icon.png` at 1024×1024 with headless Chrome (the command is in [scripts/make-icon.sh](../scripts/make-icon.sh)), then run `scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns`. README logos are in `assets/logo/`.
