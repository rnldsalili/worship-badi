---
name: release
description: >
  Cut a new Worship Badi release: pick the version, bump it, pass the gates, tag and push, wait for
  the Release workflow, then publish a GitHub release with the Mac dmg, the Windows installer, user-facing
  notes and SHA-256 checksums. Use when the user asks to release, ship, cut, publish or tag a new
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

`cargo clippy --all-targets` (zero warnings) and `cargo test` (the unit tests, then `tests/video.rs`, which prints `video: ok` and has no `test result` line). Never tag over a failed gate.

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

Checksums: `shasum -a 256 Worship-Badi-X.Y.Z-*`.

## 8. Write the notes

Start from the last release (`gh release view <last tag> --json body -q .body`) and keep its shape:

1. One sentence on what this version means for a worship team.
2. `## What's changed`, grouped under bold headings (**Faster**, **Smoother output**, **New**, **Fixed**…), one plain-language bullet per change people will notice. Merge related commits; leave out refactors, docs, tests and site changes. Mark platform-only changes (`Windows:`).
3. `## Install`: copy it from the last release, change only the version in the file names. Edit it only when signing or minimum systems changed.
4. `## Checksums (SHA-256)`: the `shasum` output in a code block.

Write in `PRODUCT.md`'s voice (warm and plain, never salesy), and claim nothing the commits don't show.

## 9. Publish

```bash
gh release create vX.Y.Z --verify-tag --title "Worship Badi X.Y.Z" --notes-file <notes.md> \
  <dir>/Worship-Badi-X.Y.Z-macos-universal.dmg <dir>/Worship-Badi-X.Y.Z-x64-setup.exe
```

Use `--draft` only when the user wants to review first. Then `gh release view vX.Y.Z` to check it is marked Latest with both assets, and give the user its URL.

## Hand-off

State the version and why, the gate results, the release URL, and what wasn't checked: neither build is opened or installed by this procedure, and both are unsigned. No agent doc changes for a version bump alone.
