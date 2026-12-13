# Release runbook

How to build, sign and ship `Worship Badi.app` and its `.dmg`, and the Windows installer. macOS: everything is in [scripts/bundle.sh](../scripts/bundle.sh); read its header for the options. Windows: [Windows](#windows). Cutting and publishing a version, step by step: the [release skill](../.agents/skills/release/SKILL.md).

## Build

1. Bump `version` in `Cargo.toml`. It becomes `CFBundleShortVersionString`, and `CFBundleVersion` unless `BUILD_NUMBER` is set.
2. Run `scripts/bundle.sh` (this Mac's architecture) or `scripts/bundle.sh --universal` (adds the Rust targets through rustup if missing).
3. Output goes to `target/bundle/`: `Worship Badi.app` and `Worship Badi <version>.dmg`. Both are ignored by git.

`[profile.release]` in `Cargo.toml` sets thin LTO and one codegen unit (the arm64 binary went from 44.9 to 36.3 MB; a full release build took 2.5 min on an M-series Mac, a rebuild after an app change about 1 min instead of 15 s). **Never add `strip` or `panic = "abort"`:** `diag.rs` writes panics with backtraces, function names included, to `crash.log` ([architecture](agents/architecture.md#diagnostics)).

For a release the dmg comes from GitHub: the `macos` job of [release.yml](../.github/workflows/release.yml) runs `scripts/bundle.sh --universal` on `macos-latest` for a `v<version>` tag (or by hand) and uploads the dmg as the workflow artifact `worship-badi-macos-universal`. It is ad hoc signed: no certificate or notary credentials are stored as repository secrets.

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

## Windows

Built on GitHub only: GPUI's Windows release build compiles shaders with `fxc.exe`, which runs only on Windows, so a Mac can cross-check debug builds but not make the installer ([development](agents/development.md#windows-cross-check)).

1. Bump `version` in `Cargo.toml`, commit, and push a tag `v<version>`. [release.yml](../.github/workflows/release.yml) fails when the tag and the version differ; it can also be run by hand (no tag check).
2. On `windows-latest` it runs `cargo build --release --locked`, then Inno Setup 6 (`choco upgrade innosetup`) on [scripts/windows/installer.iss](../scripts/windows/installer.iss) with `/DAppVersion=<version>`.
3. The installer `Worship-Badi-<version>-x64-setup.exe` is a **workflow artifact**, not a public release; the job summary gives its size and the `.exe`'s, and warns over 25 MB. Publishing is decided by hand.

What the `.exe` carries:

- **Resources** from [build.rs](../build.rs) (Windows targets only, through `embed-resource`): `assets/icon/app.ico` (16 to 256 px) as icon 1, which Explorer shows and GPUI loads for its windows, and version info from `Cargo.toml`. A release build fails without a resource compiler; a debug build warns.
- **Manifest** from GPUI (`gpui-pre`'s `windows-manifest` feature): per-monitor-v2 DPI awareness, common controls 6, `asInvoker`, segment heap. An `.exe` takes one manifest, so the app adds none. Not declared: long-path awareness and the UTF-8 code page; Rust's std and SQLite use the wide Win32 APIs and std adds the `\\?\` prefix for long paths itself.
- **No console window** (`windows_subsystem` in release), the C runtime linked statically (no VC++ redistributable), nothing downloaded at install or run time.

What the installer does:

- **Per user, no admin prompt** (`PrivilegesRequired=lowest`): the program goes to `%LOCALAPPDATA%\Programs\Worship Badi`, a Start-menu shortcut, an optional desktop one. Windows 10 or later, x64.
- Registers `worshipbadi://` under `HKCU\Software\Classes` pointing at the installed `.exe` ([operator-access](features/operator-access.md)). No `.wbservice` association: the app doesn't open a package passed as an argument yet.
- Upgrades close a running copy through the Restart Manager (`CloseApplications=force`). The `AppId` GUID in the script must never change.
- The uninstaller removes the program, the shortcuts and the `worshipbadi` key, **never** the library, media, backups or logs in `%LOCALAPPDATA%\worship-badi`.
- Languages: English, Spanish, Brazilian Portuguese and Korean (Inno Setup's own translations, picked from the Windows display language).

To do: **code signing.** Unsigned, SmartScreen warns on first run, and a Windows 11 PC with Smart App Control on is expected to refuse the installer and the `.exe` outright, with no "run anyway": it blocked this repo's own unsigned build outputs on a development PC ([development](agents/development.md#building-on-windows)); the installer itself was not tried against it. With a certificate, sign `worship-badi.exe` after the build and uncomment `SignTool`/`SignedUninstaller` in the script (its comment gives the `signtool` line). Unverified: the installer has never been run; the checklist is in the hand-off of the change that added it.

## App icon

The source is [assets/icon/icon.svg](../assets/icon/icon.svg) (the Waveform Cross mark). After changing it, render `icon.png` at 1024×1024 with headless Chrome (the command is in [scripts/make-icon.sh](../scripts/make-icon.sh)), then run `scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns` and `app.ico` (needs ImageMagick). README logos are in `assets/logo/`.
