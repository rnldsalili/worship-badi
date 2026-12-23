# Release runbook

How to build, sign and ship `Worship Badi.app` and its `.dmg`, the Windows installer and the Linux packages. macOS: everything is in [scripts/bundle.sh](../scripts/bundle.sh); read its header for the options. Windows: [Windows](#windows). Linux: [Linux](#linux). Cutting and publishing a version, step by step: the [release skill](../.agents/skills/release/SKILL.md).

## Build

1. Bump `version` in `Cargo.toml`. It becomes `CFBundleShortVersionString`, and `CFBundleVersion` unless `BUILD_NUMBER` is set.
2. Run `scripts/bundle.sh` (this Mac's architecture) or `scripts/bundle.sh --universal` (adds the Rust targets through rustup if missing).
3. Output goes to `target/bundle/`: `Worship Badi.app`, `Worship Badi <version>.dmg` and the debug files, `Worship-Badi-<version>-<target>.dSYM` (one per architecture; [crash logs](#crash-logs)). All are ignored by git.

`[profile.release]` in `Cargo.toml` sets fat LTO and one codegen unit, and `opt-level = "s"` for the crates the app runs rarely or never (listed there with why). On the arm64 binary: no LTO 44.9 MB, thin 36.6 MB, fat 32.1 MB, with the size-optimized crates 32.0 MB; benchmarks unchanged within noise. A full release build went from 4.0 to 5.9 min on an M5 with other builds running (thin LTO had been 2.5 min on a quiet machine); every rebuild redoes the whole-program LTO.

The same profile strips symbol names (`strip`, with `debug = "line-tables-only"` and `split-debuginfo = "packed"`, so the names and line tables go to a separate debug file). It changes what a crash leaves behind: [crash logs](#crash-logs). [.cargo/config.toml](../.cargo/config.toml) builds the bundled SQLite with `SQLITE_DEFAULT_MEMSTATUS=0` (no allocation statistics, which take a global mutex on every allocation and which the app never reads) for every cargo command, so CI and the three release jobs get it too; song search, package writing and library opening measured 5–15 % faster. Other size flags (`OMIT_DEPRECATED`, `OMIT_SHARED_CACHE`, no FTS3 and so on) saved 242 KB with no speed gain and were left out.

For a release the dmg comes from GitHub: the `macos` job of [release.yml](../.github/workflows/release.yml) runs `scripts/bundle.sh --universal` on `macos-latest` for a `v<version>` tag (or by hand) and uploads the dmg as the workflow artifact `worship-badi-macos-universal`. It is ad hoc signed: no certificate or notary credentials are stored as repository secrets.

## Sign and notarize

- Ad hoc by default: Gatekeeper warns on other Macs (*System Settings → Privacy & Security → Open Anyway*; right-click → *Open* only up to macOS 14).
- Developer ID: set `SIGN_IDENTITY` to the certificate's name. It signs with the hardened runtime and [scripts/entitlements.plist](../scripts/entitlements.plist) (ad hoc too). Its one exception, `com.apple.security.device.audio-input`, lets the Sermon Listener use the microphone; without it the hardened runtime blocks capture. The app is not sandboxed.
- Notarize: store credentials once with `xcrun notarytool store-credentials <profile>`, then set `NOTARY_PROFILE=<profile>` together with `SIGN_IDENTITY`. The script submits the dmg, waits, and staples it.
- The summary at the end reports the codesign check and, for a real identity, `spctl`. A Developer ID build that isn't notarized yet is expected to be rejected by `spctl`.
- Unverified: real Developer ID signing, notarization and stapling have not been run (no credentials on the development Mac).

## Constraints

- **Minimum macOS 12.0.** GPUI registers the `worshipbadi` URL scheme only on 12.0 or later. Its Metal shaders set no version: gpui-kit turns on `gpui_platform`'s `runtime_shaders`, so the binary carries the shader source and Metal compiles it on the user's Mac when a window opens (Metal caches the result). The script exports `MACOSX_DEPLOYMENT_TARGET=12.0` to keep the binary and `LSMinimumSystemVersion` in agreement.
- **Permissions:** the Info.plist carries `NSMicrophoneUsageDescription` and `NSSpeechRecognitionUsageDescription` (on-device only, nothing recorded or sent). macOS asks the first time the Sermon Listener starts; denied permissions are changed in System Settings → Privacy & Security. A `cargo run` binary has no Info.plist, so the listener refuses there with a notice ([listener](features/listener.md#recognition)).
- **Languages:** `CFBundleLocalizations` lists the six interface languages, so macOS offers the app a per-app language. The two usage descriptions stay English in the Info.plist; `assets/lproj/<code>.lproj/InfoPlist.strings` translate them (`en.lproj` is created empty), linted by `plutil` ([i18n](agents/i18n.md)).
- **URL scheme** `worshipbadi`: the Info.plist's `CFBundleURLTypes` registers it (name `<bundle id>.command`) for Stream Deck, Shortcuts and `open worshipbadi://next`. macOS learns it when the app is first opened or copied to Applications; a `cargo run` binary never receives URLs ([operator-access](features/operator-access.md)).
- **File type** `.wbservice`: the Info.plist exports the type `org.worshipbadi.service` (`UTExportedTypeDeclarations`) and opens it (`CFBundleDocumentTypes`, rank Owner); macOS draws its icon from the app's. It names the type in the Mac's language from `InfoPlist.strings`, by the English text. Trap: LaunchServices never offers an app in a temp folder (`launch-disabled in-temp-dir` in `lsregister -dump`), so try it from elsewhere, with a `BUNDLE_ID` of its own and a scratch library.
- **Bundle id** `org.worshipbadi.WorshipBadi` (override with `BUNDLE_ID`). Changing it after a release makes macOS treat the app as a different one.
- **No auto-update**, by design: an update must never interrupt a live service, and the app makes no network calls ([AGENTS.md](../AGENTS.md)). Users replace the app in Applications.
- **`NOTICES.md`** credits the Bible and hymns in the binary, so every package carries it: the app bundle (`Contents/Resources/`, with `LICENSE`), the Windows installer (`NOTICES.txt`) and both Linux packages.
- Data and logs live outside the bundle (`~/Library/Application Support/worship-badi/`), so replacing the app keeps the library.

## Windows

Built on GitHub only: GPUI's Windows release build compiles shaders with `fxc.exe`, which runs only on Windows, so a Mac can cross-check debug builds but not make the installer ([development](agents/development.md#windows-cross-check)).

1. Bump `version` in `Cargo.toml`, commit, and push a tag `v<version>`. [release.yml](../.github/workflows/release.yml) fails when the tag and the version differ; it can also be run by hand (no tag check).
2. On `windows-latest` it runs `cargo build --release --locked`, then Inno Setup 6 (`choco upgrade innosetup`) on [scripts/windows/installer.iss](../scripts/windows/installer.iss) with `/DAppVersion=<version>`.
3. The installer `Worship-Badi-<version>-x64-setup.exe` is a **workflow artifact** (and `worship_badi.pdb`, the debug file, a second one: [crash logs](#crash-logs)), not a public release; the job summary gives its size and the `.exe`'s, and warns over 25 MB. Publishing is decided by hand.

What the `.exe` carries:

- **Resources** from [build.rs](../build.rs) (Windows targets only, through `embed-resource`): `assets/icon/app.ico` (16 to 256 px) as icon 1, which Explorer shows and GPUI loads for its windows, and version info from `Cargo.toml`. A release build fails without a resource compiler; a debug build warns.
- **Manifest** from GPUI (`gpui`'s `windows-manifest` feature): per-monitor-v2 DPI awareness, common controls 6, `asInvoker`, segment heap. An `.exe` takes one manifest, so the app adds none. Not declared: long-path awareness and the UTF-8 code page; Rust's std and SQLite use the wide Win32 APIs and std adds the `\\?\` prefix for long paths itself.
- **No console window** (`windows_subsystem` in release), the C runtime linked statically (no VC++ redistributable), nothing downloaded at install or run time.

What the installer does:

- **Per user, no admin prompt** (`PrivilegesRequired=lowest`): the program goes to `%LOCALAPPDATA%\Programs\Worship Badi`, a Start-menu shortcut, an optional desktop one. Windows 10 or later, x64.
- Registers `worshipbadi://` under `HKCU\Software\Classes` pointing at the installed `.exe` ([operator-access](features/operator-access.md)). `.wbservice` files open the same way, through the `WorshipBadi.Service` key.
- Upgrades close a running copy through the Restart Manager (`CloseApplications=force`). The `AppId` GUID in the script must never change.
- The uninstaller removes the program, the shortcuts and the `worshipbadi`, `.wbservice` and `WorshipBadi.Service` keys, **never** the library, media, backups or logs in `%LOCALAPPDATA%\worship-badi`.
- Languages: English, Spanish, Brazilian Portuguese and Korean (Inno Setup's own translations, picked from the Windows display language).

To do: **code signing.** Unsigned, SmartScreen warns on first run, and a Windows 11 PC with Smart App Control on is expected to refuse the installer and the `.exe` outright, with no "run anyway": it blocked this repo's own unsigned build outputs on a development PC ([development](agents/development.md#building-on-windows)); the installer itself was not tried against it. With a certificate, sign `worship-badi.exe` after the build and uncomment `SignTool`/`SignedUninstaller` in the script (its comment gives the `signtool` line). Unverified: the installer has never been run; the checklist is in the hand-off of the change that added it.

## Linux

Two packages per architecture (x86_64 and arm64), from [scripts/linux/package.sh](../scripts/linux/package.sh) (read its header): it runs `cargo build --release --locked` and writes both into `target/linux/` for the machine's architecture, with the version from `Cargo.toml`, root-owned files, fixed modes and every time set to `SOURCE_DATE_EPOCH` (default: the last commit's), so the same binary gives byte-identical packages. It needs `dpkg-deb`, `dpkg-shlibdeps` (dpkg-dev), GNU tar and gzip. It refuses a binary that links GStreamer, GLib or Poppler. It builds with the line tables kept in the binary (packed split debug info is no use once the binary is stripped), then `objcopy` writes them and the symbols to `target/linux/Worship-Badi-<version>-linux-<arch>.debug` and packages a stripped copy that names that file (`.gnu_debuglink`).

| File | For | Contains |
|---|---|---|
| `Worship-Badi-<version>-<amd64\|arm64>.deb` | Debian 12+, Ubuntu 22.04+, Mint 21+ and LMDE 6 | `/usr/bin/worship-badi`, the launcher entry, icons, metainfo, MIME type, man page, `copyright`, `NOTICES.md`, `changelog.gz` |
| `Worship-Badi-<version>-linux-<x86_64\|arm64>.tar.gz` | every other distribution (glibc 2.35+) | the binary, `install.sh`, `uninstall.sh`, `README.txt` (what the system needs), `LICENSE`, `NOTICES.md`, `share/` (entry, icons, metainfo, MIME type) |

**Desktop files** in [assets/linux/](../assets/linux/): `org.worshipbadi.WorshipBadi.desktop`, named after `APP_ID` in `main.rs` (the Wayland app id and the X11 `WM_CLASS` GPUI sets from it, so `StartupWMClass` matches), `Exec=worship-badi %u` with `MimeType=x-scheme-handler/worshipbadi;application/x-worshipbadi-service;`, name and comment in the six languages (machine-written: native speakers should review); `org.worshipbadi.WorshipBadi.metainfo.xml` for software centres (`appstreamcli validate` passes from 0.15, Ubuntu 22.04's, on); `org.worshipbadi.WorshipBadi.mime.xml` (the `.wbservice` type, a kind of zip; installed as `share/mime/packages/org.worshipbadi.WorshipBadi.xml`); `worship-badi.1`. Icons: `assets/icon/hicolor/` (below). Keep `Categories`, the summary and the description in step with `PRODUCT.md`'s claims.

**The `.deb`'s dependencies** (written in `package.sh`, each with its reason):

- `Depends` = what `dpkg-shlibdeps` reads from the binary on the build system (libc6, libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0 with their minimum versions), then what is loaded or run at run time: `libvulkan1`, `mesa-vulkan-drivers | vulkan-icd` (no Vulkan driver = black windows), `libwayland-client0`, `xdg-desktop-portal` and a backend with a file chooser (`-gtk | -gnome | -kde`: every open and save dialog is a portal's; `-wlr` and `-xapp` have none), `gstreamer1.0-plugins-base`, `-good`, `-libav`, `gstreamer1.0-pulseaudio | gstreamer1.0-pipewire`, `poppler-utils`, `fonts-noto-core | fonts-dejavu-core`. They are `Depends`, not `Recommends`, because Mint's and some other graphical `.deb` installers skip `Recommends`, and a desktop has most of them already.
- `Recommends`: `gstreamer1.0-plugins-bad` (only `.aif`/`.aiff`), `gstreamer1.0-alsa`, `fonts-noto-core` (hand-outs print in Noto Sans), `fonts-noto-cjk` (Hangul), `xdg-utils` (a printed PDF opens in the viewer).
- **Renamed packages:** `libasound2` became `libasound2t64` in Ubuntu 24.04 and Debian 13; `package.sh` rewrites it as `libasound2t64 (…) | libasound2 (…)` if the binary ever links ALSA (a release build doesn't today). Every other name exists from Debian 12 and Ubuntu 22.04 to Ubuntu 26.04.
- No maintainer scripts: the `desktop-file-utils`, `shared-mime-info` and `hicolor-icon-theme` triggers register the launcher entry, the `worshipbadi` scheme (`mimeinfo.cache`), the `.wbservice` type and the icon on install and drop them on removal.
- `Maintainer` defaults to the `LICENSE` holder with a GitHub no-reply address; set `DEB_MAINTAINER` to change it.

**Oldest systems:** glibc 2.35 (the build's `GLIBC_2.35` symbols, from `hypotf` on arm64) rules out Debian 11 and Mint 20; Debian 12, Ubuntu 22.04, Mint 21 and LMDE 6 are the oldest. The binary must be built on the oldest supported system, so [release.yml](../.github/workflows/release.yml)'s `linux` job runs on `ubuntu-22.04` and `ubuntu-22.04-arm`; when GitHub retires that image, build in an `ubuntu:22.04` container or raise the minimum (and say so in the README and this table). Linux Mint has no arm64 release.

**The `.tar.gz`** installs per user with no root: `install.sh` copies the binary to `~/.local/bin` (`$XDG_BIN_HOME`) with `worship-badi-uninstall` beside it, and the entry (its `Exec` rewritten to the full path, quoted only when the path needs it: xdg-open's generic mode takes the first word literally), icons, metainfo and MIME type to `$XDG_DATA_HOME` (`~/.local/share`), runs `update-desktop-database` and `update-mime-database` there, then lists what the system lacks without failing: missing libraries (`ldd`), a Vulkan driver, a file chooser portal, GStreamer and each plugin set, Poppler's tools, Noto Sans and a Hangul font, `xdg-open`. `uninstall.sh` removes exactly those files by name and **never** `~/.local/share/worship-badi` (library, media, backups, logs). Neither uses `sudo` or the network. Upgrading = running the new `install.sh` (a running copy keeps its old file).

Both packages leave the library in `$XDG_DATA_HOME/worship-badi/` (`~/.local/share/worship-badi/`); removing or purging the `.deb` never touches it.

Release: the `linux` job uploads `worship-badi-<version>-linux-x86_64` and `worship-badi-<version>-linux-arm64`, each holding its `.deb` and `.tar.gz`, and the matching `…-debug` artifacts; the job summary gives sizes, the glibc floor and the dependency fields. Checked 2026-12-14 on an arm64 machine: arm64 built in `ubuntu:22.04`; x86_64 cross-compiled there and packaged in an emulated amd64 `ubuntu:22.04`. Lintian clean on both (then with an `unstripped-binary` override, gone since the binary is stripped; not re-run). `apt install --no-install-recommends` into Debian 12 and 13, Ubuntu 22.04, 24.04 and 26.04 (arm64) and Mint 21.3, Mint 22.3 and LMDE 6 (amd64, emulated): dependencies resolve, every library is found, the GStreamer elements and Poppler's tools are there, entry, scheme handler and icon are registered, purge removes them. The installed app started under Xvfb in Ubuntu 22.04 (window class, link handover; its window stayed black on Xvfb with Mesa's software Vulkan, not investigated) and drew under Hyprland from the `.tar.gz`. The workflow's `linux` job first ran 2026-12-17; its packages installed and purged cleanly in Ubuntu 22.04 (arm64, and amd64 emulated) and Debian 12 (arm64) containers, with the scheme registered where `desktop-file-utils` is installed. Unverified: the x86_64 binary has never run natively (emulated on Mint 21.3 it loaded and reached GPUI's X11 client, then Mesa's software Vulkan aborted under qemu), and no real GNOME, KDE or Cinnamon desktop has installed either package.

## Crash logs

Release binaries have no symbol names, so `crash.log`'s backtrace frames are addresses; the debug file of the same build turns them into function names, files and lines.

- **What an entry records** (`diag::init`'s panic hook): time, version, OS, then `build <commit> · <arch> · anchor <address>`: `GITHUB_SHA` at build time (`local` elsewhere), the CPU, and `diag::init`'s address in the running app, which gives the slide (ASLR) for every frame. Then the panic message with its source line, and the frames.
- **Debug files** per release: the workflow artifacts `worship-badi-macos-universal-debug` (two `.dSYM` folders), `worship-badi-<version>-windows-x64-debug` (`worship_badi.pdb`) and `worship-badi-<version>-linux-<arch>-debug` (`.debug`). Artifacts expire after 90 days, so the [release skill](../.agents/skills/release/SKILL.md) publishes them zipped with the release. A file from another build gives wrong names without an error: match the `build` line.
- **macOS and Linux:** `scripts/symbolicate.sh crash.log <the .dSYM folder or .debug file>` prints each address with its name and line (`atos` or `addr2line`). Names are Rust v0-mangled but readable; the frames left as addresses are inside std's panic machinery. A local build needs no step: std reads the `.dSYM` beside the binary and names frames itself.
- **Windows** (not scripted, untested): `llvm-pdbutil dump -publics worship_badi.pdb` gives `diag::init`'s offset; each frame's offset is `frame − anchor + that offset`, and `llvm-symbolizer --obj=worship-badi.exe --relative-address <offset>` (with the PDB beside it) names it.

Proved on macOS arm64 (2026-12-14): a forced panic on the main thread and on a spawned thread in a stripped release binary away from its dSYM wrote `crash.log`; `symbolicate.sh` named the frames down to `diag.rs`, `main.rs` and std's thread start. Linux's and Windows' steps have not been run.

## App icon

The source is [assets/icon/icon.svg](../assets/icon/icon.svg) (the Waveform Cross mark). After changing it, render `icon.png` at 1024×1024 with headless Chrome (the command is in [scripts/make-icon.sh](../scripts/make-icon.sh)), then run `scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns` (on a Mac), `app.ico` and the Linux icons in `assets/icon/hicolor/` (16 to 512 px, named after `APP_ID`; needs ImageMagick). README logos are in `assets/logo/`.
