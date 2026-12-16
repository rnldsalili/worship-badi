---
name: release
description: >
  Cut a new Worship Badi release: pick the version, bump it, pass the gates, tag and push, wait for
  the Release workflow, then publish a GitHub release with the Mac dmg, the Windows installer, the Linux
  .deb and .tar.gz packages (x86_64 and arm64), user-facing notes and SHA-256 checksums. Use when the user asks to release, ship, cut, publish or tag a new
  version, or to finish a release whose build already ran.
---

# Release

Facts about the build, signing, the installer and the workflow live in the [release runbook](../../../docs/release.md); this is the procedure. A request to release authorizes the push, the tag and the published release. It never authorizes signing changes or a site deploy.

## 1. Check the start

- On `main`, in sync with `origin/main`, nothing staged or modified (untracked `.DS_Store` is fine).
- `gh run list --workflow CI --limit 3`: CI on `HEAD` should be green or still running, not failed.
- Last version: `git tag --sort=-creatordate | head -1`. Read what changed: `git log --no-merges --format='--- %s%n%b' <last tag>..HEAD`.

## 2. Pick the version

Semver, pre-1.0: **patch** when the commits are `fix`, `perf`, `docs`, `style` or site-only; **minor** when a `feat` changes the app. Say which you picked and why. Ask the user before a major bump, or when the commits are mixed and the choice isn't clear.

## 3. Bump

- `Cargo.toml` `version`, and the `Version X.Y.Z.` sentence in `PRODUCT.md` (it states what the app is today).
- `grep -rn '<old version>' --include='*.md' --include='*.toml' --include='*.html' . | grep -v target` finds any other copy. The site links to `releases/latest`, so it needs no change.
- `Cargo.lock` follows on the next cargo command.

## 4. Gates

`python3 -I .agents/skills/quality/qa.py check`: `cargo test` (the unit tests, then `tests/video.rs`; a `video SKIP` line means it did not run, which is not a pass), `cargo clippy --all-targets -- -D warnings`, the docs check and the no-network check, ending in one `QA check: PASS` or `FAIL` line ([quality](../quality/SKILL.md)). Never tag over a failed gate.

## 5. Commit, tag, push

```bash
git add Cargo.toml Cargo.lock PRODUCT.md
git commit -m "release: X.Y.Z"          # plus the attribution trailer the session asks for
git tag -a vX.Y.Z -m "Worship Badi X.Y.Z"
git push origin main vX.Y.Z
```

The tag starts [release.yml](../../../.github/workflows/release.yml), which fails if the tag and the `Cargo.toml` version differ.

## 6. Wait for the build

`gh run list --workflow Release --limit 1` gives the run id. Wait with `gh run watch <id> --exit-status` in the background (the Windows job takes the longest). If it fails, read `gh run view <id> --log-failed`, fix the cause in a new commit, and ask the user before moving the pushed tag to it (`git tag -d vX.Y.Z && git push --delete origin vX.Y.Z`, then tag and push again).

## 7. Collect the files

Download into a new, empty scratch directory: `gh run download <id> -D <dir>`. Rename the files to the published names:

| Artifact | File it holds | Published as |
|---|---|---|
| `worship-badi-macos-universal` | `Worship Badi X.Y.Z.dmg` | `Worship-Badi-X.Y.Z-macos-universal.dmg` |
| `worship-badi-X.Y.Z-windows-x64` | `Worship-Badi-X.Y.Z-x64-setup.exe` | (same) |
| `worship-badi-X.Y.Z-linux-x86_64` | `Worship-Badi-X.Y.Z-amd64.deb`, `Worship-Badi-X.Y.Z-linux-x86_64.tar.gz` | (same) |
| `worship-badi-X.Y.Z-linux-arm64` | `Worship-Badi-X.Y.Z-arm64.deb`, `Worship-Badi-X.Y.Z-linux-arm64.tar.gz` | (same) |

Seven files. Checksums: `shasum -a 256` on those seven (Linux: `sha256sum`), one line per file.

The four `…-debug` artifacts hold the debug files that name a user's `crash.log` frames (two `.dSYM` folders, `worship_badi.pdb`, two `.debug` files; [crash logs](../../../docs/release.md#crash-logs)). Workflow artifacts expire after 90 days, so zip their contents into `Worship-Badi-X.Y.Z-debug-files.zip` (`zip -r`, keeping the `.dSYM` folders whole) and publish it as the eighth asset, outside the checksums.

## 8. Write the notes

Start from the last release (`gh release view <last tag> --json body -q .body`) and keep its shape:

1. One sentence on what this version means for a worship team.
2. `## What's changed`, grouped under bold headings (**Faster**, **Smoother output**, **New**, **Fixed**…), one plain-language bullet per change people will notice. Merge related commits; leave out refactors, docs, tests and site changes. Mark platform-only changes (`Windows:`).
3. `## Install`: copy it from the last release, change only the version in the file names. Edit it only when signing or minimum systems changed. The first release with Linux files adds a Linux part (from the README's *Install*): the `.deb` for Debian 12+, Ubuntu 22.04+ and Mint 21+ (`sudo apt install ./Worship-Badi-X.Y.Z-amd64.deb`, or open it), the `.tar.gz` for other distributions (`./install.sh`, no root), x86_64 or arm64.
4. `## Checksums (SHA-256)`: the `shasum` output in a code block.

A release whose `SCHEMA_VERSION` (in `src/db.rs`) is higher than the last release's adds one bullet: after updating, an older version refuses the library, and going back takes the copy made before the update (the README's *Go back to an earlier version*); 0.1.0–0.1.2 must never be reinstalled, as they open it anyway.

Write in `PRODUCT.md`'s voice (warm and plain, never salesy), and claim nothing the commits don't show.

## 9. Publish

```bash
gh release create vX.Y.Z --verify-tag --title "Worship Badi X.Y.Z" --notes-file <notes.md> \
  <dir>/Worship-Badi-X.Y.Z-macos-universal.dmg <dir>/Worship-Badi-X.Y.Z-x64-setup.exe \
  <dir>/Worship-Badi-X.Y.Z-amd64.deb <dir>/Worship-Badi-X.Y.Z-arm64.deb \
  <dir>/Worship-Badi-X.Y.Z-linux-x86_64.tar.gz <dir>/Worship-Badi-X.Y.Z-linux-arm64.tar.gz \
  <dir>/Worship-Badi-X.Y.Z-debug-files.zip
```

Use `--draft` only when the user wants to review first. Then `gh release view vX.Y.Z` to check it is marked Latest with all eight assets, and give the user its URL.

## 10. The first release with Linux files: tell the user what the site needs

The landing page still says Linux is coming soon, and it is deployed by hand, only when the user asks ([development](../../../docs/agents/development.md#landing-page)). After publishing the first release that carries the Linux files, list these changes for the user and make them only if asked:

- `site/public/index.html`: the hero's `Free for Mac and Windows. Linux is coming soon.` becomes `Free for Mac, Windows and Linux.`; the `description` and `og:description` metas' `for Mac and Windows` become `for Mac, Windows and Linux`; the `og:image:alt` text's `For Mac and Windows.` follows the banner below.
- The install section's *Download it* step adds `a .deb for Debian 12, Ubuntu 22.04 or Linux Mint 21 and later, or a .tar.gz for other Linux systems`, and *Install it* adds `On Linux, open the .deb, or run install.sh from the .tar.gz.`
- The link-preview banner (`site/public/img/social-banner.<hash>.png`, [development](../../../docs/agents/development.md#landing-page)) says "For Mac and Windows": redraw it in Penpot as "For Mac, Windows and Linux", re-export it over the old file, run `python3 -I site/assets.py` to rename it, and update the note in `development.md`'s *Landing page* that names its text, and the line there that says the page states "Linux as coming soon".
- `PRODUCT.md`'s systems line gains Linux with its minimums.

Then deploy only when the user says so.

## Hand-off

State the version and why, the gate results, the release URL, and what wasn't checked: no build is opened or installed by this procedure, and none is signed. No agent doc changes for a version bump alone.
